//! The graphical wizard: a web server on the loopback address that serves
//! the setup pages to the deployer's own browser.
//!
//! It listens on 127.0.0.1 only, trades a single-use token for a session
//! cookie, checks the Host and Origin of every request, and never sends a
//! secret back to the page.

use crate::folders;
use crate::host::{Host, Lock, open_in_browser};
use crate::manifest::Manifest;
use crate::model::{Answers, Log, OptionKind, SecretValue, State, StepId, VERSION, lock};
use crate::secrets::{SecretMeta, SecretStore};
use crate::steps::{
    CredentialRequest, Ctx, Tables, add_credential, install_dependency, remove_credential,
    run_step, save_state,
};
use providers::AuthOption;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use wire::{Bound, Handler, Limits, Listen, Method, Request, Response};

const PAGE: &str = include_str!("wizard.html");
const SCRIPT: &str = include_str!("wizard.js");
const STYLE: &str = include_str!("wizard.css");
const COOKIE: &str = "mandalia_setup";
/// The largest request body the wizard reads; a larger one is refused.
const MAX_BODY: usize = 64 * 1024;
/// Open connections at once. A browser keeps a few; more than this is not a person.
const MAX_CONNECTIONS: usize = 32;
/// Requests handled at once. The page asks one thing at a time.
const MAX_WORKERS: usize = 4;

#[derive(Default)]
struct Job {
    running: bool,
    what: String,
    error: String,
}

pub struct Wizard {
    host: Host,
    tables: Tables,
    state: Mutex<State>,
    log: Log,
    job: Mutex<Job>,
    token: Mutex<Option<String>>,
    session: Mutex<Option<String>>,
    finished: AtomicBool,
    /// Keeps a second setup out for as long as the wizard lives.
    _held: Mutex<Option<Lock>>,
}

#[derive(Serialize)]
struct JobView {
    running: bool,
    what: String,
    error: String,
    log: Vec<String>,
}

/// Something a page says this version does not offer.
#[derive(Serialize)]
struct Note<'a> {
    kind: OptionKind,
    text: &'a str,
}

#[derive(Serialize)]
struct View<'a> {
    version: &'static str,
    os: &'static str,
    sandbox: bool,
    /// True once the application is installed: its folder is then fixed.
    installed: bool,
    default_install: String,
    default_projects: String,
    projects_dir: String,
    install_dir: String,
    instance_dir: String,
    report_path: String,
    state: &'a State,
    options: Vec<&'a AuthOption>,
    notes: Vec<Note<'a>>,
    credentials: Vec<SecretMeta>,
    changes: Vec<String>,
    job: JobView,
}

#[derive(Deserialize)]
struct FolderBody {
    #[serde(default)]
    path: String,
}

#[derive(Deserialize)]
struct StepBody {
    step: String,
}

#[derive(Deserialize)]
struct InstallBody {
    #[serde(default)]
    accept_terms: bool,
}

#[derive(Deserialize)]
struct CredentialBody {
    kind: OptionKind,
    account: String,
    option: String,
    #[serde(default)]
    accept_terms: bool,
    value: SecretValue,
}

#[derive(Deserialize)]
struct RemoveBody {
    kind: OptionKind,
    account: String,
}

/// What a handler answers: a status and a JSON body.
type Reply = (u16, serde_json::Value);

fn problem(status: u16, message: impl Into<String>) -> Reply {
    (status, serde_json::json!({ "error": message.into() }))
}

fn ok() -> Reply {
    (200, serde_json::json!({ "ok": true }))
}

fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("no secure random numbers: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Compares without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

fn header<'a>(request: &'a Request, name: &'static str) -> Option<&'a str> {
    request.headers.get(name)
}

/// An answer with the wizard's safety headers on it.
fn answer(status: u16, content_type: &str, body: impl Into<Vec<u8>>) -> Response {
    let mut response = Response::bytes(status, content_type, body);
    for (name, value) in [
        ("Cache-Control", "no-store"),
        ("X-Content-Type-Options", "nosniff"),
        ("Referrer-Policy", "no-referrer"),
        (
            "Content-Security-Policy",
            "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
             base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    ] {
        response.headers.set(name, value);
    }
    response
}

/// Clears the running flag when a job ends, even if it ends by panicking.
struct JobGuard(Arc<Wizard>);

impl Drop for JobGuard {
    fn drop(&mut self) {
        lock(&self.0.job).running = false;
    }
}

impl Wizard {
    pub fn new(host: Host, tables: Tables, state: State) -> Result<Arc<Wizard>, String> {
        let held = host.lock_setup()?;
        Ok(Arc::new(Wizard {
            host,
            tables,
            state: Mutex::new(state),
            log: Log::new(false),
            job: Mutex::default(),
            token: Mutex::new(None),
            session: Mutex::new(None),
            finished: AtomicBool::new(false),
            _held: Mutex::new(Some(held)),
        }))
    }

    /// A fresh single-use address for the page.
    pub fn fresh_url(&self, port: u16) -> Result<String, String> {
        let token = random_token()?;
        let url = format!("http://127.0.0.1:{port}/?t={token}");
        *lock(&self.token) = Some(token);
        Ok(url)
    }

    pub fn finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }

    /// True while a step is running. The program must not end under it.
    pub fn busy(&self) -> bool {
        lock(&self.job).running
    }

    pub fn state(&self) -> State {
        lock(&self.state).clone()
    }

    fn view(&self) -> serde_json::Value {
        let state = lock(&self.state);
        let job = lock(&self.job);
        let host = self.host.placed(&state.answers);
        let instance_dir = host.instance_dir(&state.answers.instance.name);
        let view = View {
            version: VERSION,
            os: std::env::consts::OS,
            sandbox: host.sandbox,
            installed: host.installed(),
            default_install: host.default_install.display().to_string(),
            default_projects: host.default_projects.display().to_string(),
            projects_dir: folders::projects_home(&host, &state.answers)
                .display()
                .to_string(),
            install_dir: host.install_dir.display().to_string(),
            instance_dir: instance_dir.display().to_string(),
            report_path: host.report_path().display().to_string(),
            state: &state,
            options: self.tables.catalogue.options().collect(),
            notes: self
                .tables
                .catalogue
                .adapters
                .iter()
                .flat_map(|a| a.notes.iter().map(|text| Note { kind: a.kind, text }))
                .collect(),
            credentials: SecretStore::at(&host, &instance_dir).list(),
            changes: Manifest::load(&host)
                .map(|m| m.entries.iter().map(|e| e.describe()).collect())
                .unwrap_or_default(),
            job: JobView {
                running: job.running,
                what: job.what.clone(),
                error: job.error.clone(),
                log: self.log.snapshot(),
            },
        };
        serde_json::to_value(&view).unwrap_or(serde_json::Value::Null)
    }

    /// Runs long work on its own thread against a copy of the state, then
    /// puts the result back. The page polls for progress meanwhile.
    fn start_job<F>(self: &Arc<Self>, what: &str, work: F) -> Reply
    where
        F: FnOnce(&mut Ctx<'_>) -> Result<(), String> + Send + 'static,
    {
        {
            let mut job = lock(&self.job);
            if job.running {
                return problem(409, "Another step is still running.");
            }
            job.running = true;
            job.what = what.to_string();
            job.error.clear();
        }
        self.log.clear();
        let wizard = Arc::clone(self);
        std::thread::spawn(move || {
            let guard = JobGuard(Arc::clone(&wizard));
            let mut state = lock(&wizard.state).clone();
            let host = wizard.host.placed(&state.answers);
            let result = work(&mut Ctx {
                host: &host,
                tables: &wizard.tables,
                state: &mut state,
                log: &wizard.log,
            });
            *lock(&wizard.state) = state;
            if let Err(e) = result {
                lock(&wizard.job).error = e;
            }
            drop(guard);
        });
        ok()
    }

    /// Runs short work at once, holding the state.
    fn with_ctx<T>(&self, work: impl FnOnce(&mut Ctx<'_>) -> T) -> Result<T, Reply> {
        if lock(&self.job).running {
            return Err(problem(409, "Wait for the running step to finish."));
        }
        let mut state = lock(&self.state);
        let host = self.host.placed(&state.answers);
        Ok(work(&mut Ctx {
            host: &host,
            tables: &self.tables,
            state: &mut state,
            log: &self.log,
        }))
    }

    fn api(self: &Arc<Self>, path: &str, body: &str) -> Reply {
        match self.route(path, body) {
            Ok(reply) | Err(reply) => reply,
        }
    }

    fn route(self: &Arc<Self>, path: &str, body: &str) -> Result<Reply, Reply> {
        fn parse<'a, T: Deserialize<'a>>(body: &'a str) -> Result<T, Reply> {
            // The body may hold a secret, so the parser's message is not passed on.
            serde_json::from_str(body).map_err(|_| problem(400, "The request was not understood."))
        }
        {
            Ok(match path {
                "/api/answers" => {
                    let incoming: Answers = parse(body)?;
                    self.with_ctx(|ctx| {
                        // Accounts are added and removed only through the
                        // credential calls, so the page cannot rewrite them.
                        let mut answers = incoming;
                        answers.runtime_account = ctx.state.answers.runtime_account.clone();
                        answers.forge = ctx.state.answers.forge.clone();
                        let mut problems = answers.problems();
                        if problems.is_empty() {
                            problems = folders::problems(ctx.host, &answers);
                        }
                        if problems.is_empty() {
                            ctx.state.answers = answers;
                            save_state(ctx.host, ctx.state, ctx.log);
                            ok()
                        } else {
                            problem(422, problems.join(" "))
                        }
                    })?
                }
                // Folder names only, for the folder chooser. Looks, changes nothing.
                "/api/folders" => {
                    let FolderBody { path } = parse(body)?;
                    let listing = folders::list(&self.host, &path);
                    (
                        200,
                        serde_json::to_value(&listing).unwrap_or(serde_json::Value::Null),
                    )
                }
                "/api/run" => {
                    let StepBody { step } = parse(body)?;
                    match StepId::parse(&step) {
                        Some(id) => self.start_job(id.as_str(), move |ctx| {
                            run_step(ctx, id);
                            Ok(())
                        }),
                        None => problem(400, "There is no such step."),
                    }
                }
                "/api/skip" => {
                    let StepBody { step } = parse(body)?;
                    match StepId::parse(&step).filter(|id| id.optional()) {
                        Some(id) => self.with_ctx(|ctx| {
                            ctx.state.skip_step(id);
                            save_state(ctx.host, ctx.state, ctx.log);
                            ok()
                        })?,
                        None => problem(400, "That step cannot be skipped."),
                    }
                }
                "/api/install" => {
                    let InstallBody { accept_terms } = parse(body)?;
                    self.start_job("install", move |ctx| {
                        let done = install_dependency(ctx, accept_terms);
                        // Look again either way, so the page shows what is true now.
                        run_step(ctx, StepId::Dependencies);
                        done.map(|_| ())
                    })
                }
                "/api/credential" => {
                    let incoming: CredentialBody = parse(body)?;
                    let request = CredentialRequest {
                        kind: incoming.kind,
                        account: incoming.account,
                        option: incoming.option,
                        accept_terms: incoming.accept_terms,
                    };
                    match self.with_ctx(|ctx| add_credential(ctx, &request, &incoming.value))? {
                        Ok(outcome) => (
                            200,
                            serde_json::json!({
                                "stored": outcome.storable(),
                                "message": outcome.sentence(),
                                "outcome": outcome,
                            }),
                        ),
                        Err(e) => problem(422, e),
                    }
                }
                "/api/credential/remove" => {
                    let RemoveBody { kind, account } = parse(body)?;
                    match self.with_ctx(|ctx| remove_credential(ctx, kind, &account))? {
                        Ok(()) => ok(),
                        Err(e) => problem(422, e),
                    }
                }
                "/api/finish" => {
                    self.finished.store(true, Ordering::SeqCst);
                    ok()
                }
                _ => problem(404, "There is no such address."),
            })
        }
    }

    fn handle(self: &Arc<Self>, request: Request, port: u16) -> Response {
        let origin = format!("http://127.0.0.1:{port}");
        let host_ok = header(&request, "host").is_some_and(|h| h == format!("127.0.0.1:{port}"));
        let path = request.path.as_str();
        let query = request.query.as_str();
        let text = |status: u16, body: &str| answer(status, "text/plain; charset=utf-8", body);
        if !host_ok {
            return text(403, "Refused: wrong host.");
        }

        // Trade the single-use token for a session.
        if let Some(offered) = query.strip_prefix("t=").filter(|_| path == "/") {
            let mut token = lock(&self.token);
            let accepted = token.as_deref().is_some_and(|t| same(t, offered));
            let session = if accepted { random_token().ok() } else { None };
            return match session {
                Some(session) => {
                    *token = None;
                    let cookie = format!("{COOKIE}={session}; HttpOnly; SameSite=Strict; Path=/");
                    *lock(&self.session) = Some(session);
                    let mut response = text(303, "");
                    response.headers.set("Location", "/");
                    response.headers.set("Set-Cookie", cookie);
                    response
                }
                None => text(
                    403,
                    "This address has already been used. Go to the setup window and press Enter for a new one.",
                ),
            };
        }

        match (&request.method, path) {
            (Method::Get, "/wizard.js") => {
                return answer(200, "text/javascript; charset=utf-8", SCRIPT);
            }
            (Method::Get, "/wizard.css") => {
                return answer(200, "text/css; charset=utf-8", STYLE);
            }
            _ => {}
        }

        let signed_in = {
            let session = lock(&self.session);
            let cookies = header(&request, "cookie").unwrap_or_default();
            session.as_deref().is_some_and(|session| {
                cookies
                    .split(';')
                    .filter_map(|pair| pair.trim().strip_prefix(COOKIE))
                    .filter_map(|rest| rest.strip_prefix('='))
                    .any(|value| same(value, session))
            })
        };
        if !signed_in {
            return text(
                403,
                "Not signed in. Open the address shown in the setup window.",
            );
        }

        let json = |(status, value): Reply| answer(status, "application/json", value.to_string());
        match (&request.method, path) {
            (Method::Get, "/") => answer(200, "text/html; charset=utf-8", PAGE),
            (Method::Get, "/api/state") => json((200, self.view())),
            (Method::Post, _) => {
                if header(&request, "origin") != Some(origin.as_str()) {
                    return json(problem(403, "Refused: wrong origin."));
                }
                // The server already refuses a body over the cap; this keeps the
                // rule in one place with the code that depends on it.
                let reply = match std::str::from_utf8(&request.body) {
                    Ok(body) if request.body.len() <= MAX_BODY => self.api(path, body),
                    Ok(_) | Err(_) => problem(400, "The request was not understood."),
                };
                json(reply)
            }
            _ => text(404, "There is no such address."),
        }
    }

    /// Serves requests until setup is finished. The server answers from the
    /// moment it was bound; until this is called it says it is busy.
    pub fn serve(self: &Arc<Self>, server: &Server, port: u16) {
        *lock(&server.door.wizard) = Some((Arc::clone(self), port));
        server
            .door
            .opened
            .store(true, std::sync::atomic::Ordering::SeqCst);
        while !self.finished() {
            std::thread::sleep(Duration::from_millis(200));
        }
        // The answer to the last request is already sent. Stop taking others.
        *lock(&server.door.wizard) = None;
    }
}

/// What the wire server calls for each request: the wizard, once it is there.
struct Door {
    wizard: Mutex<Option<(Arc<Wizard>, u16)>>,
    /// True once the wizard has been plugged in at least once (so a later empty slot means finished).
    opened: std::sync::atomic::AtomicBool,
}

impl Handler for Door {
    fn handle(&self, request: Request) -> Response {
        // A request that arrives in the instant between binding and serving waits a
        // moment for the wizard instead of being turned away (the old server queued it).
        let mut taken = lock(&self.wizard).clone();
        for _ in 0..50 {
            if taken.is_some() || self.opened.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            taken = lock(&self.wizard).clone();
        }
        match taken {
            Some((wizard, port)) => wizard.handle(request, port),
            None => answer(
                503,
                "text/plain; charset=utf-8",
                "Setup is still starting. Try again in a moment.",
            ),
        }
    }
}

/// The wizard's listening side: a web server on the loopback address only.
/// Dropping it stops the server and waits for its threads.
pub struct Server {
    door: Arc<Door>,
    inner: wire::Server,
}

impl Server {
    /// Stops the server now and waits for its threads to end.
    pub fn stop(self) -> Result<(), String> {
        self.inner
            .stop()
            .map_err(|e| format!("could not stop the wizard: {e}"))
    }
}

/// Binds the wizard to a free port on the loopback address.
pub fn bind() -> Result<(Server, u16), String> {
    let door = Arc::new(Door {
        wizard: Mutex::new(None),
        opened: std::sync::atomic::AtomicBool::new(false),
    });
    let limits = Limits {
        body_bytes: MAX_BODY,
        connections: MAX_CONNECTIONS,
        workers: MAX_WORKERS,
        ..Limits::default()
    };
    let inner = wire::serve(
        Listen::Tcp(std::net::SocketAddr::from(([127, 0, 0, 1], 0))),
        limits,
        door.clone(),
    )
    .map_err(|e| format!("could not start the wizard: {e}"))?;
    let Bound::Tcp(address) = inner.address() else {
        return Err("could not start the wizard: no port".to_string());
    };
    Ok((Server { door, inner }, address.port()))
}

/// Opens the wizard in the deployer's browser and serves it until they
/// finish. Returns the final state.
pub fn run(host: Host, tables: Tables, state: State, open_browser: bool) -> Result<State, String> {
    let (server, port) = bind()?;
    let wizard = Wizard::new(host, tables, state)?;
    let url = wizard.fresh_url(port)?;

    println!("mandalia setup {VERSION}");
    println!();
    println!("Setup runs in your browser, at this address:");
    println!("  {url}");
    println!();
    println!("Keep this window open until setup says it is finished.");
    println!("Closed the page? Press Enter here to open it again.");
    if open_browser && let Err(e) = open_in_browser(&url) {
        println!("The browser could not be opened ({e}). Open the address above yourself.");
    }

    // Each Enter hands out a new single-use address.
    let reopen = Arc::clone(&wizard);
    std::thread::spawn(move || {
        let mut line = String::new();
        while !reopen.finished() {
            line.clear();
            match std::io::stdin().read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if let Ok(url) = reopen.fresh_url(port) {
                        println!("  {url}");
                        if open_browser {
                            let _ = open_in_browser(&url);
                        }
                    }
                }
            }
        }
    });

    wizard.serve(&server, port);
    // Stop taking requests before the program ends.
    server.stop()?;
    // Let a running step finish before the program ends.
    while lock(&wizard.job).running {
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(wizard.state())
}
