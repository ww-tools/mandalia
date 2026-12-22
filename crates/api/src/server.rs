//! Starting and stopping: the two listeners over one `App`.

use crate::auth::{Auth, RUNNER_TOKEN_LIFE, TokenRole};
use crate::dispatch::{App, admit};
use crate::logs::Logs;
use crate::routes::BLOB;
use crate::settings::Settings;
use crate::vault::Vault;
use domain::types::{ForgeId, ProjectId, RunnerId};
use engine::{Clock, Engine};
use providers::Catalogue;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use wire::{Admission, Bound, Limits, Listen, Request, Response, Server};

/// How long a request in hand may still take once the interface is told to stop.
const STOP_GRACE: Duration = Duration::from_secs(1);

/// One listener over the `App`. Every request is decided at its head.
struct Front {
    app: Arc<App>,
    workers: bool,
}

impl wire::Handler for Front {
    fn admit(&self, head: &Request) -> Admission {
        admit(&self.app, head, self.workers)
    }

    /// Never asked: [`Front::admit`] always says what is to be done.
    fn handle(&self, _: Request) -> Response {
        Response::bytes(500, "text/plain", "Something went wrong on our side.")
    }
}

/// Where a log line goes.
pub type LogSink = Arc<dyn Fn(&str) + Send + Sync>;

/// Where a new project's code is copied from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeFrom<'a> {
    Folder(&'a std::path::Path),
    Address(&'a str),
}

/// Copies a new project's code into the data folder. The message says why it could not, in
/// words for the person.
pub type CopyCode = Arc<dyn Fn(&ProjectId, CodeFrom<'_>) -> Result<(), String> + Send + Sync>;

/// What the interface is started with.
#[derive(Clone)]
pub struct ApiConfig {
    /// The app's listener.
    pub listen: Listen,
    /// The workers' listener; it serves `/runner/v1` only.
    pub runner_listen: Listen,
    /// The data root: sign-in records and attempt logs are kept under it.
    pub root: PathBuf,
    /// The folder with the built interface (ADR 0007).
    pub web_dir: PathBuf,
    /// The environment's variables, which may set and lock settings. The caller reads them.
    pub env: Vec<(String, String)>,
    /// What keys can be stored and how each is tried out.
    pub catalogue: Catalogue,
    /// The digest of this release's images; empty when it is not known.
    pub engine_digest: String,
    /// The secret the app's shell shows to be given a window.
    pub session_secret: Option<String>,
    /// The folders a project may be added from; nothing outside them is listed.
    pub folder_roots: Vec<PathBuf>,
    /// The code host connection a new project gets.
    pub forge: ForgeId,
    /// Run before a project is added, so that no project is added without its code.
    pub copy_code: CopyCode,
    /// Where the sign-ins with a program's own sign-in run; `None`: nowhere on this computer.
    pub sign_ins: Option<Arc<dyn crate::desk::SignInDesk>>,
    /// The fixed choices of this release, shown by `/about`.
    pub flags: BTreeMap<String, Value>,
    /// The same clock the engine has.
    pub clock: Arc<dyn Clock>,
    pub log: LogSink,
    /// How long a listener of the stream may take nothing before it is cut.
    pub stream_stall: Duration,
}

#[derive(Debug)]
pub enum StartError {
    /// The settings file cannot be used (`prepare_start` should have been called).
    Settings(Vec<(String, String)>),
    /// The data root could not be read or written.
    Records(std::io::Error),
    /// An address could not be listened on.
    Listen(wire::WireError),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::Settings(_) => f.write_str("The settings file cannot be used."),
            StartError::Records(_) => f.write_str("The data folder could not be used."),
            StartError::Listen(_) => f.write_str("The program could not start listening."),
        }
    }
}

impl std::error::Error for StartError {}

/// The running interface. Dropping it stops it.
pub struct Running {
    app: Arc<App>,
    /// The app's listener, then the workers'.
    bound: (Bound, Bound),
    servers: Vec<Server>,
}

/// Starts both listeners and returns at once.
pub fn start(engine: Arc<Engine>, config: ApiConfig) -> Result<Running, StartError> {
    std::fs::create_dir_all(&config.root).map_err(StartError::Records)?;
    let auth =
        Auth::open(&config.root, config.session_secret.clone()).map_err(StartError::Records)?;
    let settings = Settings::open(&config.root, &config.env, config.clock.now())
        .map_err(StartError::Settings)?;
    let extra = config.session_secret.iter().cloned().collect();
    let logs = Logs::new(&config.root, extra, config.env.clone()).map_err(StartError::Records)?;
    let vault = Vault::new(&config.root, config.catalogue.clone());
    let (listen, runner_listen) = (config.listen.clone(), config.runner_listen.clone());
    let app = App::new(engine, auth, logs, settings, vault, config);
    let serve = |listen: Listen, limits: Limits, workers: bool| {
        let app = Arc::clone(&app);
        wire::serve(listen, limits, Arc::new(Front { app, workers })).map_err(StartError::Listen)
    };
    let main = serve(
        listen,
        Limits {
            body_bytes: 1024 * 1024,
            ..Limits::default()
        },
        false,
    )?;
    let workers = serve(
        runner_listen,
        Limits {
            body_bytes: BLOB,
            workers: 64,
            read: Duration::from_secs(60),
            ..Limits::default()
        },
        true,
    )?;
    let bound = (main.address(), workers.address());
    Ok(Running {
        app,
        bound,
        servers: vec![main, workers],
    })
}

impl Running {
    pub fn address(&self) -> Bound {
        self.bound.0.clone()
    }

    pub fn runner_address(&self) -> Bound {
        self.bound.1.clone()
    }

    /// Call once the program is ready: the settings it started with are the ones to go back
    /// to from now on, and the marker the start left is cleared.
    pub fn ready(&self) -> std::io::Result<()> {
        let text = self.app.settings.live().started_text.clone();
        crate::start::reached_ready(&self.app.config.root, &text)
    }

    /// Keeps the hash of a token the caller already holds (the admin token setup made).
    pub fn add_token(&self, role: TokenRole, secret: &str) -> std::io::Result<()> {
        self.app.auth.add_token(role, secret, None, None)
    }

    /// Makes a token. A runner token may name the worker it is for; otherwise it belongs to
    /// the worker that first registers with it.
    pub fn issue_token(
        &self,
        role: TokenRole,
        runner: Option<RunnerId>,
    ) -> std::io::Result<String> {
        let expires = (role == TokenRole::Runner && runner.is_none())
            .then(|| self.app.config.clock.now().plus(RUNNER_TOKEN_LIFE));
        self.app.auth.issue_token(role, runner, expires)
    }

    /// Bytes read from callers on both listeners since the start.
    pub fn bytes_received(&self) -> u64 {
        self.servers.iter().map(Server::bytes_received).sum()
    }

    /// Ends long polls and streams and stops taking calls. A request in hand has a moment to
    /// finish; one that takes longer is left behind.
    pub fn stop(mut self) {
        self.app.stopping.store(true, Ordering::SeqCst);
        self.app.wake();
        for server in std::mem::take(&mut self.servers) {
            server.stop_within(STOP_GRACE);
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.app.stopping.store(true, Ordering::SeqCst);
        self.app.wake();
    }
}
