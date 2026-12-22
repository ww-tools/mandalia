//! `mandalia serve`: reads the data folder, opens the records, starts the engine and both
//! listeners, and writes plain log lines until it is told to stop.
//!
//! Stopping. The standard library cannot catch a signal without `unsafe`, and nothing the
//! program depends on offers one, so a clean stop is asked for: `mandalia stop` leaves a file
//! in the data folder, a line `stop` on standard input does the same, and
//! `--stop-on-stdin-close` stops when the program holding the other end goes away. A signal
//! ends the process at once; the records are saved in whole steps, and the next start goes on.

use crate::args::Args;
use crate::failure::Failure;
use crate::kernel::{ADDRESS_FILE, running_on, token_file};
use crate::offline;
use crate::output::out;
use crate::work;
use api::{ApiConfig, Running, StartPlan, TokenRole};
use domain::time::Span;
use engine::{Clock, Engine, EngineConfig, Housekeeping, PhaseOutcome, SystemClock};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;
use store::{EventQuery, Options, Store, StoreError};

/// What `mandalia stop` leaves in the data folder.
pub const STOP_FILE: &str = "stop-request";
const SETTINGS_FILE: &str = "config.toml";
const LOOK_EVERY: Duration = Duration::from_millis(200);
const EVENTS: usize = 200;

/// The name of the worker that `serve` itself runs.
const BUILT_IN: &str = "builtin";

struct Asked {
    listen_all: bool,
    migrate: bool,
    web: Option<PathBuf>,
    session_secret: Option<String>,
    stop_on_close: bool,
}

fn asked(mut args: Args) -> Result<Asked, Failure> {
    let migrate = args.flag("--migrate");
    let listen_all = args.flag("--listen-all");
    let stop_on_close = args.flag("--stop-on-stdin-close");
    let web = args.option("--web")?.map(PathBuf::from);
    let session_secret = match args.option("--session-secret-file")? {
        None => None,
        Some(file) => {
            let text = std::fs::read_to_string(file)
                .map_err(|_| Failure::from("the session secret file cannot be read"))?;
            Some(text.trim().to_string()).filter(|t| !t.is_empty())
        }
    };
    args.done()?;
    Ok(Asked {
        listen_all,
        migrate,
        web,
        session_secret,
        stop_on_close,
    })
}

fn log(line: &str) {
    out(format!("{} {line}", SystemClock.now().to_rfc3339()));
}

/// A refusal of the records in its one sentence, with what to do when there is something.
fn records(error: &StoreError) -> Failure {
    let hint = if matches!(error, StoreError::NeedsMigration { .. }) {
        " Start with: mandalia serve --migrate"
    } else {
        ""
    };
    Failure::refused(format!("{}{hint}", error.plain()))
}

/// Refuses, before the start leaves its marker, records that this program must not open. A
/// damaged file is left to the real open: a restore that was asked for may replace it.
fn preflight(data: &Path, migrate: bool) -> Result<(), Failure> {
    match Store::open(data, Options::default()) {
        Err(e @ (StoreError::Locked | StoreError::NewerSchema { .. } | StoreError::NotOurs)) => {
            Err(records(&e))
        }
        Err(e @ StoreError::NeedsMigration { .. }) if !migrate => Err(records(&e)),
        Ok(_) | Err(_) => Ok(()),
    }
}

/// The folders a project may be added from: the person's own folder, the place for new
/// projects and the ones the settings name.
fn folder_roots(plan: &StartPlan) -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    home.map(PathBuf::from)
        .into_iter()
        .chain([PathBuf::from(&plan.config.projects.home)])
        .chain(plan.config.project.iter().map(|p| PathBuf::from(&p.path)))
        .filter(|p| p.is_absolute())
        .collect()
}

fn api_config(data: &Path, plan: &StartPlan, asked: &Asked) -> Result<ApiConfig, Failure> {
    let loopback = |port: u16| wire::Listen::Tcp(([127, 0, 0, 1], port).into());
    let runner_listen = match &plan.config.instance.runner_listen {
        None => loopback(0),
        Some(text) => wire::Listen::Tcp(text.parse().map_err(|_| {
            Failure::refused("instance.runner_listen must be an address and a port.")
        })?),
    };
    let web_dir = asked.web.clone().unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("web")))
            .unwrap_or_else(|| data.join("web"))
    });
    // Inside a container the port is reached from outside only when every address of the
    // container answers; whoever starts the container publishes it to this computer alone.
    let listen = if asked.listen_all {
        wire::Listen::Tcp(([0, 0, 0, 0], plan.config.instance.port).into())
    } else {
        loopback(plan.config.instance.port)
    };
    Ok(ApiConfig {
        listen,
        runner_listen,
        root: data.to_path_buf(),
        web_dir,
        env: variables(),
        catalogue: setup::catalogue::Catalogue::load().map_err(Failure::from)?,
        engine_digest: String::new(),
        session_secret: asked.session_secret.clone(),
        folder_roots: folder_roots(plan),
        forge: offline::forge_ids(&plan.config)
            .into_iter()
            .next()
            .ok_or_else(|| Failure::from("there is no code host connection"))?,
        copy_code: work::copy_code(data.to_path_buf()),
        flags: Default::default(),
        clock: Arc::new(SystemClock),
        log: Arc::new(log),
        stream_stall: Duration::from_secs(30),
    })
}

/// The variables that are text; one that is not cannot name a setting or a key.
fn variables() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .collect()
}

/// The variables that set settings.
pub fn own_variables() -> Vec<(String, String)> {
    let mut all = variables();
    all.retain(|(k, _)| k.starts_with(domain::names::ENV_PREFIX));
    all
}

/// Writes a small file that only this account can read.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())
}

/// Keeps the sign-in key of scripts, making one the first time.
fn admin_key(data: &Path, running: &Running) -> Result<(), Failure> {
    let unkept = |_| Failure::from("the sign-in key of the data folder could not be kept");
    let file = token_file(data);
    match std::fs::read_to_string(&file) {
        Ok(token) if !token.trim().is_empty() => running
            .add_token(TokenRole::Admin, token.trim())
            .map_err(unkept),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(unkept(e)),
        // None yet, or one that was only half written.
        Ok(_) | Err(_) => {
            let token = running
                .issue_token(TokenRole::Admin, None)
                .map_err(unkept)?;
            write_private(&file, &token).map_err(unkept)
        }
    }
}

/// The newest event now, so that only what happens from here on is logged.
fn newest_event(engine: &Engine) -> Option<u64> {
    let query = EventQuery {
        order: store::Order::Newest,
        ..EventQuery::default()
    };
    let page = engine.read_store(|s| s.events(&query, None, 1)).ok()?;
    page.items.first().map(|e| e.seq)
}

/// One line for each new event, with the ids it names.
fn log_events(engine: &Engine, after: &mut Option<u64>) {
    let query = EventQuery::default();
    let Ok(page) = engine.read_store(|s| s.events(&query, *after, EVENTS)) else {
        return;
    };
    for stored in page.items {
        let event = &stored.event;
        let mut line = format!(
            "event seq={} kind={} stream={}",
            stored.seq, event.kind, event.stream
        );
        for name in [
            "project", "ticket", "run", "step", "attempt", "runner", "incident",
        ] {
            if let Some(id) = event.payload[name].as_str()
                && id.bytes().all(|b| b.is_ascii_graphic())
            {
                line.push_str(&format!(" {name}={id}"));
            }
        }
        log(&line);
        *after = Some(stored.seq);
    }
}

fn log_failed_phases(engine: &Engine, seen: &mut u64) {
    let Some(report) = engine.last_tick() else {
        return;
    };
    if report.tick == *seen {
        return;
    }
    *seen = report.tick;
    for phase in report.phases {
        if let PhaseOutcome::Failed(why) = phase.outcome {
            log(&format!(
                "serve tick={} phase={} failed: {why}",
                report.tick,
                phase.phase.name()
            ));
        }
    }
}

/// True when a line `stop` came, or standard input closed and that was to be taken so.
fn listen_to_stdin(stop_on_close: bool) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let told = stop.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            match line {
                Ok(line) if line.trim() == "stop" => return told.store(true, Ordering::SeqCst),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        if stop_on_close {
            told.store(true, Ordering::SeqCst);
        }
    });
    stop
}

fn start_engine(data: &Path, plan: &StartPlan, migrate: bool) -> Result<Engine, Failure> {
    let options = Options {
        migrate_at: migrate.then(|| SystemClock.now()),
        ..Options::default()
    };
    let store = Store::open(data, options).map_err(|e| records(&e))?;
    let seconds = u64::from(plan.config.limits.tick_seconds);
    // Housekeeping starts with the person's backup settings, so that the first tick does not
    // thin the backups by other numbers.
    let backup = &plan.config.backup;
    let config = EngineConfig {
        tick_every: Some(Duration::from_secs(seconds)),
        housekeeping: Some(Housekeeping {
            backup_every: Span::from_hours(backup.every_hours.into()),
            backups_kept: usize::try_from(backup.keep).unwrap_or(usize::MAX),
            ..Housekeeping::default()
        }),
        ..EngineConfig::default()
    };
    let engine = Engine::start(
        store,
        Arc::new(SystemClock),
        work::adapters(&plan.config, data),
        config,
    )
    .map_err(|e| Failure::from(e.plain()))?;
    match engine.load_settings(&plan.config) {
        Ok(domain::command::Reply::Refused(refusal)) => Err(Failure::refused(refusal.message)),
        Ok(_) => Ok(engine),
        Err(e) => Err(Failure::from(e.plain())),
    }
}

/// Where a program on this computer reaches a listener bound to this address.
fn here(bound: wire::Bound) -> Result<std::net::SocketAddr, Failure> {
    let wire::Bound::Tcp(mut address) = bound else {
        return Err("the program could not say where it listens".into());
    };
    if address.ip().is_unspecified() {
        address.set_ip([127, 0, 0, 1].into());
    }
    Ok(address)
}

/// The worker on this computer: the same worker loop as anywhere else, speaking to the
/// workers' listener with a key made now.
struct BuiltIn {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    /// Keeps any other worker out of the data folder.
    _held: std::fs::File,
}

fn built_in(plan: &StartPlan, data: &Path, running: &Running) -> Result<Option<BuiltIn>, Failure> {
    if !plan.config.runner.builtin.enabled {
        return Ok(None);
    }
    let unkept = |_| Failure::from("the key of the worker could not be kept");
    let name = domain::types::RunnerId::parse(BUILT_IN)
        .map_err(|_| Failure::from("the worker has no usable name"))?;
    let token = running
        .issue_token(TokenRole::Runner, Some(name))
        .map_err(unkept)?;
    let address = here(running.runner_address())?;
    let identity = work::Identity {
        kernel: wire::Target::http(&address.ip().to_string(), address.port()),
        token,
        instance: plan.config.instance.name.clone(),
    };
    let worker = match work::worker(&plan.config, data, identity) {
        Ok(worker) => worker,
        Err(why) => {
            log(&format!("serve worker not started: {why}"));
            return Ok(None);
        }
    };
    let Some(held) = work::hold_data(data) else {
        log("serve worker not started: another worker already works in this data folder");
        return Ok(None);
    };
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::spawn(move || worker.run(&flag));
    log("serve worker started");
    Ok(Some(BuiltIn {
        stop,
        thread,
        _held: held,
    }))
}

pub fn serve(args: Args, data: &Path) -> Result<u8, Failure> {
    let asked = asked(args)?;
    let data = &work::full_path(data)?;
    if !data.join(SETTINGS_FILE).is_file() {
        return Err(Failure::refused(
            "This data folder is not set up yet. Run: mandalia setup --defaults --data-root FOLDER",
        ));
    }
    preflight(data, asked.migrate)?;
    let env = own_variables();
    let plan = api::prepare_start(data, &env, SystemClock.now())
        .map_err(|e| Failure::refused(e.to_string()))?;
    for key in &plan.undone {
        log(&format!("serve undone setting={key}"));
    }
    if let Some(backup) = &plan.restored {
        log(&format!("serve restored backup={backup}"));
    }
    if let Some(why) = &plan.restore_failed {
        log(&format!("serve restore failed: {why}"));
    }
    let stop_file = data.join(STOP_FILE);
    let _ = std::fs::remove_file(&stop_file);
    // Left by a run that ended without tidying up.
    let _ = std::fs::remove_file(data.join(ADDRESS_FILE));
    work::clear_stale_locks(data)?;
    let engine = Arc::new(start_engine(data, &plan, asked.migrate)?);
    let mut after = newest_event(&engine);
    let running = api::start(engine.clone(), api_config(data, &plan, &asked)?)
        .map_err(|e| Failure::refused(e.to_string()))?;
    admin_key(data, &running)?;
    // The first tick now, so that the program is ready without waiting for one.
    engine.tick();
    let address = here(running.address())?;
    write_private(&data.join(ADDRESS_FILE), &address.to_string())
        .map_err(|_| Failure::from("the data folder could not be written"))?;
    running
        .ready()
        .map_err(|_| Failure::from("the data folder could not be written"))?;
    log(&format!("serve ready address={address}"));
    let worker = built_in(&plan, data, &running)?;

    let told = listen_to_stdin(asked.stop_on_close);
    let mut tick = 0;
    while !told.load(Ordering::SeqCst) && !stop_file.exists() {
        log_events(&engine, &mut after);
        log_failed_phases(&engine, &mut tick);
        std::thread::sleep(LOOK_EVERY);
    }
    log("serve stopping");
    // The worker stops its steps, the engine finishes its tick, then the listeners stop,
    // then the records are closed.
    if let Some(worker) = &worker {
        worker.stop.store(true, Ordering::SeqCst);
    }
    engine.stop();
    log_events(&engine, &mut after);
    running.stop();
    if let Some(worker) = worker {
        let _ = worker.thread.join();
    }
    drop(engine);
    let _ = std::fs::remove_file(data.join(ADDRESS_FILE));
    let _ = std::fs::remove_file(&stop_file);
    log("serve stopped");
    Ok(0)
}

/// Leaves the request to stop, and waits until the engine has taken its address away.
pub fn stop(data: &Path) -> Result<u8, Failure> {
    let address = data.join(ADDRESS_FILE);
    if !address.is_file() || !running_on(data) {
        return Err(Failure::refused(
            "mandalia is not running for this data folder.",
        ));
    }
    std::fs::write(data.join(STOP_FILE), "stop\n")
        .map_err(|_| Failure::from("the data folder could not be written"))?;
    for _ in 0..300 {
        if !address.exists() {
            out("Stopped.");
            return Ok(0);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(Failure::refused(
        "mandalia did not stop. It may have ended without tidying up.",
    ))
}
