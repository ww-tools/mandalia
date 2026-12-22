//! One request: find the row of the table, check who calls, read the request strictly, run
//! the handler, and write one log line with the ids it concerns.

use crate::auth::{Auth, TokenInfo, TokenRole, same};
use crate::error::ApiError;
use crate::files;
use crate::logs::Logs;
use crate::routes::{ROUTES, Role, Route};
use crate::server::ApiConfig;
use crate::settings::Settings;
use crate::vault::Vault;
use domain::command::{Command, Reply};
use domain::names;
use domain::state::State;
use domain::time::Time;
use domain::types::sha256_hex;
use engine::Engine;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;
use wire::{Request, Response};

const REMEMBERED: usize = 512;
const KEY_MAX: usize = 128;

/// What a handler gives back.
pub enum Answer {
    Json(Value),
    Bytes(&'static str, Vec<u8>),
    Stream(Receiver<Vec<u8>>),
    /// The single-use address was used: the session cookie's value.
    SignedIn(String),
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
    /// The ids this request concerns, for its log line.
    pub ids: Vec<(&'static str, String)>,
}

impl Call {
    pub fn concerns(&mut self, what: &'static str, id: impl ToString) {
        let id = id.to_string();
        if !self.ids.iter().any(|(w, i)| *w == what && *i == id) {
            self.ids.push((what, id));
        }
    }

    pub fn param(&self, name: &str) -> &str {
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

pub fn unreadable() -> ApiError {
    ApiError::bad_request("The request could not be read.")
}

/// A saved answer for a request key, so that a repeat gets the first answer.
struct Remembered {
    key: String,
    request: String,
    status: u16,
    body: Value,
}

/// Everything a handler may use.
pub struct App {
    pub engine: Arc<Engine>,
    pub auth: Auth,
    pub logs: Logs,
    pub settings: Settings,
    pub vault: Vault,
    pub config: ApiConfig,
    pub stopping: AtomicBool,
    pub streams: AtomicUsize,
    changed: (Mutex<u64>, Condvar),
    remembered: Mutex<VecDeque<Remembered>>,
    me: Weak<App>,
    registering: Mutex<()>,
    files: Mutex<()>,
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
            engine,
            auth,
            logs,
            settings,
            vault,
            config,
            stopping: AtomicBool::new(false),
            streams: AtomicUsize::new(0),
            changed: (Mutex::new(0), Condvar::new()),
            remembered: Mutex::new(VecDeque::new()),
        })
    }

    /// The shared handle, for a thread that outlives its request.
    pub fn shared(&self) -> Option<Arc<App>> {
        self.me.upgrade()
    }

    pub fn registering(&self) -> MutexGuard<'_, ()> {
        self.registering
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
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
    pub fn wake(&self) {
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
            Reply::Refused(refusal) => Err(ApiError::from(&refusal)),
            reply @ (Reply::Done
            | Reply::Created(_)
            | Reply::Duplicate(_)
            | Reply::RunStarted(_)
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

    fn recall(&self, key: &str, request: &str) -> Option<Result<(u16, Value), ApiError>> {
        let all = self
            .remembered
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let found = all.iter().find(|r| r.key == key)?;
        Some(if found.request == request {
            Ok((found.status, found.body.clone()))
        } else {
            Err(ApiError::conflict(
                "That request number was already used for a different request, so nothing was done.",
            ))
        })
    }

    fn remember(&self, key: String, request: String, status: u16, body: Value) {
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
            (200, response)
        }
        Answer::Stream(chunks) => (200, Response::stream(200, "text/event-stream", chunks)),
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
fn interface_file(app: &App, request: &Request) -> Response {
    let who = caller(app, request);
    let signed_in = matches!(who, Caller::Window)
        || matches!(&who, Caller::Token(t) if t.role == TokenRole::Admin);
    if !signed_in {
        return refuse(&request.path, &sign_in_first());
    }
    let api = request.path.starts_with("/api/")
        || request.path == "/api"
        || request.path.starts_with("/runner/");
    if api || request.method.as_str() != "GET" {
        return refuse(
            &request.path,
            &ApiError::not_found("There is nothing at that address."),
        );
    }
    match files::serve(&app.config.web_dir, &request.path) {
        Some((content_type, bytes)) => {
            let mut response = Response::bytes(200, content_type, bytes);
            response.headers.add("x-content-type-options", "nosniff");
            response.headers.add("x-frame-options", "DENY");
            if content_type.starts_with("text/html") {
                response.headers.add("cache-control", "no-store");
            }
            response
        }
        None => refuse(
            &request.path,
            &ApiError::not_found("There is nothing at that address."),
        ),
    }
}

/// Answers one request of one listener.
pub fn handle(app: &App, request: Request, workers: bool) -> Response {
    let mut same_path = false;
    let mut found = None;
    for route in ROUTES.iter().filter(|r| r.for_workers() == workers) {
        if let Some(params) = matches(route.path, &request.path) {
            same_path = true;
            if route.method == request.method.as_str() {
                found = Some((route, params));
                break;
            }
        }
    }
    let Some((route, params)) = found else {
        if same_path {
            let error = if matches!(caller(app, &request), Caller::Nobody) {
                sign_in_first()
            } else {
                ApiError::new(405, "bad_request", "That cannot be done at this address.")
            };
            return refuse(&request.path, &error);
        }
        if workers {
            let error = if matches!(caller(app, &request), Caller::Nobody) {
                sign_in_first()
            } else {
                ApiError::not_found("There is nothing at that address.")
            };
            return json_response(error.status, &error.body());
        }
        return interface_file(app, &request);
    };
    let mut call = Call {
        params,
        query: BTreeMap::new(),
        body: Vec::new(),
        caller: Caller::Nobody,
        key: None,
        last_event_id: request.headers.get("last-event-id").map(str::to_string),
        ids: Vec::new(),
    };
    let path = request.path.clone();
    let (status, code, response) = match run(app, route, request, &mut call) {
        Ok((status, response)) => (status, None, response),
        Err(error) => (error.status, Some(error.code), refuse(&path, &error)),
    };
    // The health checks come every few seconds and change nothing.
    if !matches!(route.path, "/healthz" | "/readyz") {
        log_line(app, route.method, route.path, status, code, &call.ids);
    }
    response
}

fn admit(app: &App, route: &Route, request: &Request) -> Result<Caller, ApiError> {
    if route.role == Role::Public {
        return Ok(Caller::Nobody);
    }
    let who = caller(app, request);
    if matches!(who, Caller::Nobody) {
        return Err(sign_in_first());
    }
    if !allowed(route, &who) {
        return Err(ApiError::forbidden());
    }
    if matches!(who, Caller::Window) && route.method != "GET" && !own_page(request) {
        return Err(ApiError::forbidden());
    }
    Ok(who)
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
    call.caller = admit(app, route, &request)?;
    if request.body.len() > route.max_body {
        return Err(ApiError::too_large());
    }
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
    if let (Some(key), Some(print)) = (&call.key, &fingerprint)
        && let Some(saved) = app.recall(key, print)
    {
        let (status, body) = saved?;
        return Ok((status, json_response(status, &body)));
    }
    let outcome = (route.handler)(app, call);
    if let (Some(key), Some(print)) = (call.key.clone(), fingerprint) {
        match &outcome {
            Ok(Answer::Json(body)) => app.remember(key, print, 200, body.clone()),
            Err(e) if e.status < 500 => app.remember(key, print, e.status, e.body()),
            Ok(_) | Err(_) => {}
        }
    }
    Ok(render(outcome?))
}
