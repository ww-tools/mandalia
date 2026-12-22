//! `mandalia serve`: reads the data folder, opens the records, starts the engine and both
//! listeners, and writes plain log lines until it is told to stop.
//!
//! Stopping. The system's own stop signal (`docker stop`, Ctrl+C) asks for it, and so do
//! `mandalia stop`, which leaves a file in the data folder, a line `stop` on standard input,
//! and `--stop-on-stdin-close` when the program holding the other end goes away. The program
//! takes no more calls, lets the write in hand finish and closes the records within a few
//! seconds. Steps that are running are not waited for: the next start gives them out again.

use crate::args::Args;
use crate::failure::Failure;
use crate::kernel::{ADDRESS_FILE, running_on, token_file};
use crate::offline;
use crate::output::out;
use crate::work;
use adapters::sign_in::SignIns;
use api::{ApiConfig, Running, StartPlan, TokenRole};
use domain::state::State;
use domain::time::Span;
use domain::types::{AttemptId, RunId, StepId};
use engine::{Clock, Engine, EngineConfig, Housekeeping, PhaseOutcome, SystemClock};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use store::{EventQuery, Options, Store, StoreError};

/// What `mandalia stop` leaves in the data folder.
pub(crate) const STOP_FILE: &str = "stop-request";
const SETTINGS_FILE: &str = "config.toml";
const LOOK_EVERY: Duration = Duration::from_millis(200);
const EVENTS: usize = 200;
/// How long a stop waits for the engine and the worker before it leaves them behind.
pub(crate) const STOP_WAIT: Duration = Duration::from_secs(3);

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
        catalogue: setup::steps::Tables::load()
            .map_err(Failure::from)?
            .catalogue,
        engine_digest: String::new(),
        session_secret: asked.session_secret.clone(),
        folder_roots: folder_roots(plan),
        forge: offline::forge_ids(&plan.config)
            .into_iter()
            .next()
            .ok_or_else(|| Failure::from("there is no code host connection"))?,
        copy_code: work::copy_code(data.to_path_buf()),
        sign_ins: None,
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
pub(crate) fn own_variables() -> Vec<(String, String)> {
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

const EVENT_IDS: [&str; 7] = [
    "project", "ticket", "run", "step", "attempt", "runner", "incident",
];

/// The ids an event names, in its payload and in the name of its stream.
fn named_by(stream: &str, payload: &Value) -> BTreeMap<&'static str, String> {
    let of_stream = stream.split_once('/');
    EVENT_IDS
        .into_iter()
        .filter_map(|name| {
            let own = of_stream.filter(|(kind, _)| *kind == name);
            let id = payload[name].as_str().or(own.map(|(_, id)| id))?;
            let plain = id.bytes().all(|b| b.is_ascii_graphic());
            plain.then(|| (name, id.to_string()))
        })
        .collect()
}

/// Adds the ids that go with the ones an event names: an attempt's step, a step's run, a
/// run's request.
fn completed(state: &State, ids: &mut BTreeMap<&'static str, String>) {
    let parsed = |ids: &BTreeMap<&str, String>, name: &str| ids.get(name).cloned();
    if let Some(a) = parsed(ids, "attempt")
        .and_then(|text| AttemptId::parse(&text).ok())
        .and_then(|id| state.attempt(&id))
    {
        ids.entry("step").or_insert_with(|| a.step.to_string());
    }
    if let Some(step) = parsed(ids, "step")
        .and_then(|text| StepId::parse(&text).ok())
        .and_then(|id| state.step(&id))
    {
        ids.entry("run").or_insert_with(|| step.run.to_string());
    }
    if let Some(ticket) = parsed(ids, "run")
        .and_then(|text| RunId::parse(&text).ok())
        .and_then(|id| state.run(&id))
        .and_then(|run| run.ticket.as_ref())
    {
        ids.entry("ticket").or_insert_with(|| ticket.to_string());
    }
}

/// One line for each new event, with the ids it concerns.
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
        let mut ids = named_by(&event.stream, &event.payload);
        engine.read(|state| completed(state, &mut ids));
        for name in EVENT_IDS {
            if let Some(id) = ids.get(name) {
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
fn listen_to_stdin(stop_on_close: bool, told: Arc<AtomicBool>) {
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
}

/// A flag the system's stop signal sets.
pub(crate) fn stop_flag() -> Result<Arc<AtomicBool>, Failure> {
    let flag = Arc::new(AtomicBool::new(false));
    wire::stop_on_signal(Arc::clone(&flag))
        .map_err(|_| Failure::from("the program could not listen for the request to stop"))?;
    Ok(flag)
}

/// Waits for a thread until `until`; false when it is still at work then.
pub(crate) fn ended_by(thread: JoinHandle<()>, until: Instant) -> bool {
    while !thread.is_finished() {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = thread.join();
    true
}

/// Takes no more work and no more calls, lets the write in hand finish and closes the records.
fn shut_down(
    engine: Arc<Engine>,
    running: Running,
    worker: Option<BuiltIn>,
    after: &mut Option<u64>,
) {
    log("serve stopping");
    let until = Instant::now() + STOP_WAIT;
    if let Some(worker) = &worker {
        worker.stop.store(true, Ordering::SeqCst);
    }
    let stopping = Arc::clone(&engine);
    let ticking = std::thread::spawn(move || stopping.stop());
    running.stop();
    if let Some(worker) = worker
        && !ended_by(worker.thread, until)
    {
        log("serve left a step behind");
    }
    if !ended_by(ticking, until) {
        // A call to the outside is still open. It is done again at the next start.
        log("serve left a call behind");
    }
    // Every write is made under the engine's lock: this waits for the one in hand.
    log_events(&engine, after);
    drop(engine);
}

fn start_engine(
    data: &Path,
    plan: &StartPlan,
    migrate: bool,
    sign_ins: Option<Arc<SignIns>>,
) -> Result<Engine, Failure> {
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
        work::adapters(&plan.config, data, sign_ins),
        config,
    )
    .map_err(|e| Failure::from(e.plain()))?;
    renew_programs(&engine, data);
    match engine.load_settings(&plan.config) {
        Ok(domain::command::Reply::Refused(refusal)) => Err(Failure::refused(refusal.message)),
        Ok(_) => Ok(engine),
        Err(e) => Err(Failure::from(e.plain())),
    }
}

/// A release with a new pin of a program fetches it in the same way as before. The kernel
/// refuses this until the program's terms, as linked now, were accepted on its pages.
fn renew_programs(engine: &Engine, data: &Path) {
    for program in work::declared_programs() {
        if !adapters::program::outdated(data, &program) {
            continue;
        }
        let asked = engine.submit(domain::command::Command::InstallProgram {
            terms: setup::record::terms_version(&program.terms_link),
            name: program.name,
            version: program.version,
        });
        if let Err(e) = asked {
            log(&format!("a program could not be asked for: {}", e.plain()));
        }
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
        own_code: false,
        credentials: Some(work::credentials(data.to_path_buf())),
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

pub(crate) fn serve(args: Args, data: &Path) -> Result<u8, Failure> {
    let asked = asked(args)?;
    let data = &work::full_path(data)?;
    if !data.join(SETTINGS_FILE).is_file() {
        return Err(Failure::refused(
            "This data folder is not set up yet. Run: mandalia setup --defaults --data-root FOLDER",
        ));
    }
    // Taken over before anything is opened, so that a stop during the start is not lost.
    let told = stop_flag()?;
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
    let sign_ins = work::sign_ins(&plan.config, data);
    let engine = Arc::new(start_engine(data, &plan, asked.migrate, sign_ins.clone())?);
    let mut after = newest_event(&engine);
    let mut for_api = api_config(data, &plan, &asked)?;
    for_api.sign_ins = sign_ins.map(|s| s as Arc<dyn api::SignInDesk>);
    let running =
        api::start(engine.clone(), for_api).map_err(|e| Failure::refused(e.to_string()))?;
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

    listen_to_stdin(asked.stop_on_close, Arc::clone(&told));
    let mut tick = 0;
    while !told.load(Ordering::SeqCst) && !stop_file.exists() {
        log_events(&engine, &mut after);
        log_failed_phases(&engine, &mut tick);
        std::thread::sleep(LOOK_EVERY);
    }
    shut_down(engine, running, worker, &mut after);
    let _ = std::fs::remove_file(data.join(ADDRESS_FILE));
    let _ = std::fs::remove_file(&stop_file);
    log("serve stopped");
    Ok(0)
}

/// Leaves the request to stop, and waits until the engine has taken its address away.
pub(crate) fn stop(data: &Path) -> Result<u8, Failure> {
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
