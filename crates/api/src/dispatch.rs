//! One request: find the row of the table and check who calls before any of the body is read,
//! then read the request strictly, run the handler, and write one log line with the ids it
//! concerns.

use crate::auth::{Auth, TokenInfo, TokenRole, same};
use crate::error::ApiError;
use crate::files;
use crate::handlers::git::{GIT_AT_ONCE, GIT_WAITING, Slots};
use crate::logs::Logs;
use crate::routes::{ROUTES, Role, Route};
use crate::server::ApiConfig;
use crate::settings::Settings;
use crate::vault::Vault;
use adapters::smart_http::GitResponse;
use domain::command::{Command, Reply};
use domain::names;
use domain::state::State;
use domain::time::Time;
use domain::types::{AttemptId, RunId, StepId, TicketId, sha256_hex};
use engine::Engine;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;
use wire::{Admission, Headers, Request, Response};

const REMEMBERED: usize = 512;
/// The kinds of id that go with every answer and log line about one of them.
const WORK_IDS: &[&str] = &["ticket", "run", "step", "attempt"];
const KEY_MAX: usize = 128;

type Recalled = Result<(u16, Value), ApiError>;

/// What a handler gives back.
pub enum Answer {
    Json(Value),
    Bytes(&'static str, Vec<u8>),
    Stream(Receiver<Vec<u8>>),
    /// The single-use address was used: the session cookie's value.
    SignedIn(String),
    /// What git's own server answered.
    Git(GitResponse),
}

impl Answer {
    pub fn json<T: Serialize>(value: &T) -> Result<Answer, ApiError> {
        serde_json::to_value(value)
            .map(Answer::Json)
            .map_err(|_| ApiError::server("The answer could not be written."))
    }
}

#[derive(Clone, Debug)]
pub enum Caller {
    Nobody,
    Window,
    Shell,
    Token(TokenInfo),
}

/// One request as a handler sees it.
pub struct Call {
    pub params: BTreeMap<&'static str, String>,
    pub query: BTreeMap<String, String>,
    pub body: Vec<u8>,
    pub caller: Caller,
    pub key: Option<String>,
    pub last_event_id: Option<String>,
    pub headers: Headers,
    /// The ids this request concerns, for its log line.
    pub ids: Vec<(&'static str, String)>,
}

impl Call {
    pub(crate) fn concerns(&mut self, what: &'static str, id: impl ToString) {
        let id = id.to_string();
        if !self.ids.iter().any(|(w, i)| *w == what && *i == id) {
            self.ids.push((what, id));
        }
    }

    pub(crate) fn param(&self, name: &str) -> &str {
        self.params.get(name).map_or("", String::as_str)
    }

    /// A path part that must be an id of one kind.
    pub fn id<T>(
        &mut self,
        name: &str,
        what: &'static str,
        parse: impl Fn(&str) -> Option<T>,
    ) -> Result<T, ApiError>
    where
        T: ToString,
    {
        let id = parse(self.param(name))
            .ok_or_else(|| ApiError::bad_request("That id is not written right."))?;
        self.concerns(what, id.to_string());
        Ok(id)
    }

    /// The body as `T`; unknown fields, wrong types and doubled fields are refused.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, ApiError> {
        let text = if self.body.is_empty() {
            &b"{}"[..]
        } else {
            &self.body
        };
        // A JSON array would otherwise be accepted as a struct, field by field.
        if text.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return Err(unreadable());
        }
        serde_json::from_slice(text).map_err(|_| unreadable())
    }
}

pub(crate) fn unreadable() -> ApiError {
    ApiError::bad_request("The request could not be read.")
}

/// A saved answer for a request key, so that a repeat gets the first answer.
struct Remembered {
    key: String,
    request: String,
    status: u16,
    body: Value,
    ids: Vec<(&'static str, String)>,
}

/// Everything a handler may use.
pub struct App {
    pub engine: Arc<Engine>,
    pub auth: Auth,
    pub logs: Logs,
    pub settings: Settings,
    pub vault: Vault,
    pub config: ApiConfig,
    /// Room for the requests of git, which are held in memory whole.
    pub git: Slots,
    pub stopping: AtomicBool,
    pub streams: AtomicUsize,
    changed: (Mutex<u64>, Condvar),
    remembered: Mutex<VecDeque<Remembered>>,
    me: Weak<App>,
    registering: Mutex<()>,
    files: Mutex<()>,
    accounts: Mutex<()>,
    /// The request numbers being worked on now, and the sign that one of them is done.
    in_hand: (Mutex<BTreeSet<String>>, Condvar),
}

/// Holds a request number while its request is worked on.
struct InHand<'a> {
    app: &'a App,
    key: String,
}

impl Drop for InHand<'_> {
    fn drop(&mut self) {
        let mut all = self
            .app
            .in_hand
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        all.remove(&self.key);
        self.app.in_hand.1.notify_all();
    }
}

impl App {
    pub fn new(
        engine: Arc<Engine>,
        auth: Auth,
        logs: Logs,
        settings: Settings,
        vault: Vault,
        config: ApiConfig,
    ) -> Arc<App> {
        Arc::new_cyclic(|me| App {
            me: me.clone(),
            registering: Mutex::new(()),
            files: Mutex::new(()),
            accounts: Mutex::new(()),
            in_hand: (Mutex::new(BTreeSet::new()), Condvar::new()),
            engine,
            auth,
            logs,
            settings,
            vault,
            config,
            git: Slots::new(GIT_AT_ONCE, GIT_WAITING),
            stopping: AtomicBool::new(false),
            streams: AtomicUsize::new(0),
            changed: (Mutex::new(0), Condvar::new()),
            remembered: Mutex::new(VecDeque::new()),
        })
    }

    /// The shared handle, for a thread that outlives its request.
    pub(crate) fn shared(&self) -> Option<Arc<App>> {
        self.me.upgrade()
    }

    pub(crate) fn registering(&self) -> MutexGuard<'_, ()> {
        self.registering
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// One change of the AI connection at a time, so that two never take one name.
    pub(crate) fn accounts(&self) -> MutexGuard<'_, ()> {
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One writer at a time for the small files the interface keeps.
    pub fn files(&self) -> MutexGuard<'_, ()> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn now(&self) -> Time {
        self.config.clock.now()
    }

    /// A copy of the state as it is now, to read from without holding the engine.
    pub fn state(&self) -> State {
        self.engine.read(State::clone)
    }

    pub fn stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// Wakes whoever waits for something to change.
    pub(crate) fn wake(&self) {
        let mut count = self
            .changed
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *count = count.wrapping_add(1);
        self.changed.1.notify_all();
    }

    /// Sleeps until `wake` or `limit`.
    pub fn wait(&self, limit: Duration) {
        let count = self
            .changed
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let _ = self.changed.1.wait_timeout(count, limit);
    }

    /// Gives the engine a command, under the request's key when it has one. A refusal by the
    /// domain comes back in the interface's codes.
    pub fn submit(&self, call: &Call, command: Command) -> Result<Reply, ApiError> {
        match self.send(call, command)? {
            Reply::Refused(refusal) | Reply::Late(refusal) => Err(ApiError::from(&refusal)),
            reply @ (Reply::Done
            | Reply::Created(_)
            | Reply::Duplicate(_)
            | Reply::RunStarted(_)
            | Reply::Drafted(_)
            | Reply::Imported { .. }
            | Reply::Assignments(_)
            | Reply::Cancellations(_)) => Ok(reply),
        }
    }

    /// The same, with a refusal as the reply it is.
    pub fn send(&self, call: &Call, command: Command) -> Result<Reply, ApiError> {
        let reply = match &call.key {
            Some(key) => self.engine.submit_keyed(key, command),
            None => self.engine.submit(command),
        }?;
        self.wake();
        Ok(reply)
    }

    /// Waits while the same request is in hand, so that a repeat sent meanwhile gets the
    /// first answer and is not done a second time.
    fn take_in_hand(&self, key: &str) -> InHand<'_> {
        let all = self
            .in_hand
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut all = self
            .in_hand
            .1
            .wait_while(all, |all| all.contains(key))
            .unwrap_or_else(PoisonError::into_inner);
        all.insert(key.to_string());
        InHand {
            app: self,
            key: key.to_string(),
        }
    }

    fn recall(&self, key: &str, request: &str, call: &mut Call) -> Option<Recalled> {
        let all = self
            .remembered
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let found = all.iter().find(|r| r.key == key)?;
        Some(if found.request == request {
            for (what, id) in &found.ids {
                call.concerns(what, id);
            }
            Ok((found.status, found.body.clone()))
        } else {
            Err(ApiError::conflict(
                "That request number was already used for a different request, so nothing was done.",
            ))
        })
    }

    fn remember(&self, key: String, request: String, status: u16, body: Value, call: &Call) {
        let mut all = self
            .remembered
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if all.iter().any(|r| r.key == key) {
            return;
        }
        while all.len() >= REMEMBERED {
            all.pop_front();
        }
        all.push_back(Remembered {
            key,
            request,
            status,
            body,
            ids: call.ids.clone(),
        });
    }
}

fn matches(pattern: &'static str, path: &str) -> Option<BTreeMap<&'static str, String>> {
    let mut params = BTreeMap::new();
    let mut wanted = pattern.split('/');
    let mut given = path.split('/');
    loop {
        match (wanted.next(), given.next()) {
            (None, None) => return Some(params),
            (Some(w), Some(g)) => {
                if let Some(name) = w.strip_prefix('{').and_then(|w| w.strip_suffix('}')) {
                    let value = files::percent_decode(g)?;
                    if value.is_empty() {
                        return None;
                    }
                    params.insert(name, value);
                } else if w != g {
                    return None;
                }
            }
            (None, Some(_)) | (Some(_), None) => return None,
        }
    }
}

fn cookie<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request
        .headers
        .get_all("cookie")
        .flat_map(|line| line.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(n, _)| *n == name)
        .map(|(_, v)| v)
}

/// The caller, from a bearer token or else the window's cookie. A bearer text that is wrong
/// is nobody, whatever cookie comes with it.
fn caller(app: &App, request: &Request) -> Caller {
    let now = app.now();
    if let Some(header) = request.headers.get("authorization") {
        let secret = header.strip_prefix("Bearer ").unwrap_or("").trim();
        return if secret.is_empty() {
            Caller::Nobody
        } else if let Some(token) = app.auth.token(secret, now) {
            Caller::Token(token)
        } else if app.auth.is_shell_secret(secret) {
            Caller::Shell
        } else {
            Caller::Nobody
        };
    }
    match cookie(request, "session") {
        Some(value) if app.auth.has_session(value, now) => Caller::Window,
        Some(_) | None => Caller::Nobody,
    }
}

fn allowed(route: &Route, caller: &Caller) -> bool {
    let token = |role: TokenRole| matches!(caller, Caller::Token(t) if t.role == role);
    match route.role {
        Role::Public => true,
        Role::Window => matches!(caller, Caller::Window) || token(TokenRole::Admin),
        Role::Admin => {
            token(TokenRole::Admin)
                || (matches!(caller, Caller::Shell) && route.path == "/api/v1/session/grant")
        }
        Role::Runner => token(TokenRole::Runner),
    }
}

/// A change made with the window's cookie must come from the kernel's own page.
fn own_page(request: &Request) -> bool {
    let Some(host) = request.headers.get("host") else {
        return false;
    };
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        Some(_) | None => host,
    };
    let loopback = matches!(name, "127.0.0.1" | "localhost" | "[::1]");
    let origin = request.headers.get("origin").unwrap_or("");
    loopback
        && request.headers.get("x-window") == Some("1")
        && origin
            .strip_prefix("http://")
            .is_some_and(|o| same(o, host))
}

fn query_of(route: &Route, text: &str) -> Result<BTreeMap<String, String>, ApiError> {
    let bad = || ApiError::bad_request("The address has a part that is not understood.");
    let mut out = BTreeMap::new();
    for pair in text.split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = files::percent_decode(&value.replace('+', " ")).ok_or_else(bad)?;
        if !route.query.contains(&name) || out.insert(name.to_string(), value).is_some() {
            return Err(bad());
        }
    }
    Ok(out)
}

fn sign_in_first() -> ApiError {
    ApiError::new(
        401,
        "not_signed_in",
        format!("Open {} from its icon.", names::PRODUCT),
    )
}

fn json_response(status: u16, body: &Value) -> Response {
    let mut response = Response::bytes(status, "application/json", body.to_string().into_bytes());
    response.headers.add("cache-control", "no-store");
    response.headers.add("x-content-type-options", "nosniff");
    response
}

fn refuse(path: &str, error: &ApiError) -> Response {
    if path.starts_with("/api/") || path.starts_with("/runner/") || path == "/readyz" {
        json_response(error.status, &error.body())
    } else {
        Response::bytes(
            error.status,
            "text/plain; charset=utf-8",
            error.message.clone(),
        )
    }
}

fn render(answer: Answer) -> (u16, Response) {
    match answer {
        Answer::Json(value) => (200, json_response(200, &value)),
        Answer::Bytes(content_type, bytes) => {
            let mut response = Response::bytes(200, content_type, bytes);
            response.headers.add("x-content-type-options", "nosniff");
            // Saved, never shown: what agents made must not run as a page of ours.
            response.headers.add("content-disposition", "attachment");
            (200, response)
        }
        Answer::Stream(chunks) => (200, Response::stream(200, "text/event-stream", chunks)),
        Answer::Git(git) => {
            let mut headers = Headers::new();
            for (name, value) in git.headers {
                headers.add(name, value);
            }
            let response = Response {
                status: git.status,
                headers,
                body: wire::Body::Bytes(git.body),
            };
            (git.status, response)
        }
        Answer::SignedIn(session) => {
            let mut response = Response::bytes(303, "text/plain", Vec::new());
            response.headers.add("location", "/");
            response.headers.add(
                "set-cookie",
                format!(
                    "session={session}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}",
                    crate::auth::SESSION_LIFE.millis() / 1000
                ),
            );
            response.headers.add("cache-control", "no-store");
            (303, response)
        }
    }
}

fn log_line(
    app: &App,
    method: &str,
    route: &str,
    status: u16,
    code: Option<&str>,
    ids: &[(&str, String)],
) {
    let mut line = format!("api method={method} route={route} status={status}");
    if let Some(code) = code {
        line.push_str(&format!(" code={code}"));
    }
    for (what, id) in ids {
        // An id is shown only as it was checked: no spaces, no line breaks.
        let id: String = id
            .chars()
            .filter(|c| c.is_ascii_graphic())
            .take(80)
            .collect();
        line.push_str(&format!(" {what}={id}"));
    }
    (app.config.log)(&line);
}

/// The interface's own files, for a signed-in window.
fn interface_file(app: &Arc<App>, head: &Request) -> Admission {
    let who = caller(app, head);
    let signed_in = matches!(who, Caller::Window)
        || matches!(&who, Caller::Token(t) if t.role == TokenRole::Admin);
    if !signed_in {
        return Admission::Refuse(refuse(&head.path, &sign_in_first()));
    }
    let api =
        head.path.starts_with("/api/") || head.path == "/api" || head.path.starts_with("/runner/");
    if api || head.method.as_str() != "GET" {
        return Admission::Refuse(nothing_at(&head.path));
    }
    let app = Arc::clone(app);
    Admission::Read {
        body_limit: 0,
        then: Box::new(move |request| send_file(&app, &request)),
    }
}

fn nothing_at(path: &str) -> Response {
    refuse(
        path,
        &ApiError::not_found("There is nothing at that address."),
    )
}

fn send_file(app: &App, request: &Request) -> Response {
    let Some((content_type, bytes)) = files::serve(&app.config.web_dir, &request.path) else {
        return nothing_at(&request.path);
    };
    let mut response = Response::bytes(200, content_type, bytes);
    response.headers.add("x-content-type-options", "nosniff");
    response.headers.add("x-frame-options", "DENY");
    if content_type.starts_with("text/html") {
        response.headers.add("cache-control", "no-store");
    }
    response
}

/// An address no row has for this method, or none at all.
fn no_route(app: &Arc<App>, head: &Request, workers: bool, same_path: bool) -> Admission {
    if !same_path && !workers {
        return interface_file(app, head);
    }
    let error = if matches!(caller(app, head), Caller::Nobody) {
        sign_in_first()
    } else if same_path {
        ApiError::new(405, "bad_request", "That cannot be done at this address.")
    } else {
        ApiError::not_found("There is nothing at that address.")
    };
    Admission::Refuse(refuse(&head.path, &error))
}

/// The ids written in the address itself, so that a refusal and its log line carry them too.
/// Only text that reads as an id of its kind is taken.
fn path_ids(route: &Route, call: &mut Call) {
    let at = route.path;
    let (name, what) =
        if at.starts_with("/api/v1/tickets/{id}") || at.starts_with("/api/v1/questions/{id}") {
            ("id", "ticket")
        } else if at.starts_with("/api/v1/approvals/{step}") {
            ("step", "step")
        } else if at.starts_with("/api/v1/runs/{id}") {
            ("id", "run")
        } else if at.starts_with("/api/v1/attempts/{id}") {
            ("id", "attempt")
        } else {
            return;
        };
    let text = call.param(name);
    let id = match what {
        "ticket" => TicketId::parse(text).ok().map(|i| i.to_string()),
        "step" => StepId::parse(text).ok().map(|i| i.to_string()),
        "run" => RunId::parse(text).ok().map(|i| i.to_string()),
        _ => AttemptId::parse(text).ok().map(|i| i.to_string()),
    };
    if let Some(id) = id {
        call.concerns(what, id);
    }
}

/// The one rule of who may send what: decided from the head, before any of the body is read.
/// What a worker holds can change while its body arrives, so a handler that depends on that
/// looks again.
fn gate(app: &App, route: &Route, head: &Request, call: &mut Call) -> Result<(), ApiError> {
    call.caller = admit_caller(app, route, head)?;
    let announced = head
        .headers
        .get("content-length")
        .and_then(|v| v.trim().parse::<u64>().ok());
    if announced.is_some_and(|n| n > route.max_body as u64) {
        return Err(ApiError::too_large());
    }
    if let Some(may) = route.may {
        call.query = query_of(route, &head.query)?;
        may(app, call)?;
    }
    Ok(())
}

fn admit_caller(app: &App, route: &Route, head: &Request) -> Result<Caller, ApiError> {
    if route.role == Role::Public {
        return Ok(Caller::Nobody);
    }
    let who = caller(app, head);
    if matches!(who, Caller::Nobody) {
        return Err(sign_in_first());
    }
    let unregistered = route.registered && !matches!(&who, Caller::Token(t) if t.runner.is_some());
    if !allowed(route, &who) || unregistered {
        return Err(ApiError::forbidden());
    }
    if matches!(who, Caller::Window) && route.method != "GET" && !own_page(head) {
        return Err(ApiError::forbidden());
    }
    Ok(who)
}

/// Answers a refusal or what the handler made, and writes the log line.
fn finish(
    app: &App,
    route: &Route,
    path: &str,
    call: &Call,
    outcome: Result<(u16, Response), ApiError>,
) -> Response {
    let (status, code, response) = match outcome {
        Ok((status, response)) => (status, None, response),
        Err(mut error) => {
            // The log names the work a refused caller asked about; the answer does not tell
            // it what that work belongs to.
            for (what, id) in call.ids.iter().filter(|_| error.status != 403) {
                if WORK_IDS.contains(what) {
                    error
                        .extra
                        .entry(what.to_string())
                        .or_insert_with(|| Value::String(id.clone()));
                }
            }
            (error.status, Some(error.code), refuse(path, &error))
        }
    };
    // The health checks come every few seconds and change nothing.
    if !matches!(route.path, "/healthz" | "/readyz") {
        log_line(app, route.method, route.path, status, code, &call.ids);
    }
    response
}

/// Says what is done with one request of one listener, from its head alone.
pub(crate) fn admit(app: &Arc<App>, head: &Request, workers: bool) -> Admission {
    let mut same_path = false;
    let mut found = None;
    for route in ROUTES.iter().filter(|r| r.for_workers() == workers) {
        if let Some(params) = matches(route.path, &head.path) {
            same_path = true;
            if route.method == head.method.as_str() {
                found = Some((route, params));
                break;
            }
        }
    }
    let Some((route, params)) = found else {
        return no_route(app, head, workers, same_path);
    };
    let mut call = Call {
        params,
        query: BTreeMap::new(),
        body: Vec::new(),
        caller: Caller::Nobody,
        key: None,
        last_event_id: head.headers.get("last-event-id").map(str::to_string),
        headers: head.headers.clone(),
        ids: Vec::new(),
    };
    path_ids(route, &mut call);
    match gate(app, route, head, &mut call) {
        Err(error) => Admission::Refuse(finish(app, route, &head.path, &call, Err(error))),
        Ok(()) => {
            let app = Arc::clone(app);
            Admission::Read {
                body_limit: route.max_body,
                then: Box::new(move |request| {
                    let path = request.path.clone();
                    let outcome = run(&app, route, request, &mut call);
                    finish(&app, route, &path, &call, outcome)
                }),
            }
        }
    }
}

fn request_key(route: &Route, request: &Request) -> Result<Option<String>, ApiError> {
    let Some(key) = request
        .headers
        .get("idempotency-key")
        .filter(|_| route.command)
    else {
        return Ok(None);
    };
    let sound =
        !key.is_empty() && key.len() <= KEY_MAX && key.bytes().all(|b| b.is_ascii_graphic());
    if sound {
        Ok(Some(key.to_string()))
    } else {
        Err(ApiError::bad_request(
            "The request number is not written right.",
        ))
    }
}

fn run(
    app: &App,
    route: &Route,
    request: Request,
    call: &mut Call,
) -> Result<(u16, Response), ApiError> {
    call.query = query_of(route, &request.query)?;
    if matches!(route.input, crate::routes::Input::None)
        && !matches!(request.body.as_slice(), b"" | b"{}")
    {
        return Err(unreadable());
    }
    call.key = request_key(route, &request)?;
    let fingerprint = call.key.as_ref().map(|_| {
        let who = match &call.caller {
            Caller::Token(t) => t.hash.as_str(),
            Caller::Nobody | Caller::Window | Caller::Shell => "person",
        };
        let mut text = format!(
            "{who} {} {}?{}\n",
            route.method, request.path, request.query
        )
        .into_bytes();
        text.extend_from_slice(&request.body);
        sha256_hex(&text)
    });
    call.body = request.body;
    let _held = call.key.as_deref().map(|key| app.take_in_hand(key));
    if let (Some(key), Some(print)) = (call.key.clone(), fingerprint.as_ref())
        && let Some(saved) = app.recall(&key, print, call)
    {
        let (status, body) = saved?;
        return Ok((status, json_response(status, &body)));
    }
    let outcome = (route.handler)(app, call);
    if let (Some(key), Some(print)) = (call.key.clone(), fingerprint) {
        match &outcome {
            Ok(Answer::Json(body)) => app.remember(key, print, 200, body.clone(), call),
            Err(e) if e.status < 500 => app.remember(key, print, e.status, e.body(), call),
            Ok(_) | Err(_) => {}
        }
    }
    Ok(render(outcome?))
}
