//! The runner: one loop that speaks the runner protocol and does the work it is given.
//!
//! It registers, asks for work, and for each assignment prepares the workspace, starts step
//! containers, streams their log, keeps the kernel informed, and reports raw facts. The
//! kernel decides what the facts mean. The built-in runner is this same loop started inside
//! the kernel process with a token the kernel made; there is no other way in.
//!
//! The runner works on the data root it is given: the project repositories and the ticket
//! workspaces are files there, and the step containers mount folders of it. The built-in
//! runner is given the kernel's own; a runner elsewhere keeps a copy of the code in a folder
//! of its own and moves it over git (ADR 0014).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod agent;
mod checks;
mod deliver;
mod protocol;
mod reports;
mod sandbox;
mod task;
mod verify;

pub use adapters::containers::{DataRoot, ImageId};
pub use adapters::runtime_scripted::ScriptedRuntime;

use adapters::containers::ContainerEngine;
use adapters::remote::Remote;
use adapters::repos::Repos;
use adapters::workspace::Workspaces;
use domain::command::Assignment;
use domain::types::AttemptId;
use protocol::{Kernel, Progress};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use task::Task;

/// Everything a runner is told. Nothing is read from the environment or a file.
pub struct Config {
    /// Where the runner protocol is served.
    pub kernel: wire::Target,
    /// The runner's own token. It is never printed or written.
    pub token: String,
    pub labels: Vec<String>,
    /// How much work at once, in weight units.
    pub capacity: u32,
    /// The data root as this process sees it.
    pub data_root: PathBuf,
    /// True when the data root is this runner's own: the code is then moved over git from and
    /// to the kernel. False when it is the kernel's data root.
    pub own_code: bool,
    /// The data root as the container engine knows it.
    pub engine_data: DataRoot,
    /// Where the container engine listens.
    pub engine: wire::Target,
    /// The name of this installation, on every container.
    pub instance: String,
    /// The image for a step whose project names none.
    pub step_image: ImageId,
    /// The path of the program inside the step image, when it plays the practice agent there.
    /// Without one the practice script is given to a shell directly.
    pub launcher: Option<String>,
    /// Memory and processor share for each unit of a step's weight.
    pub memory_per_weight: u64,
    pub cpu_millis_per_weight: u32,
    pub heartbeat: Duration,
    /// How often leftover containers are looked for.
    pub collect_every: Duration,
    /// How long one request for work may wait at the kernel.
    pub claim_wait: Duration,
    /// The first wait after a failed call, and the longest.
    pub retry_first: Duration,
    pub retry_most: Duration,
    /// The longest one run of git may take.
    pub git_limit: Duration,
}

/// Where the kernel at `target` serves git to its workers.
fn git_address(target: &wire::Target) -> Option<String> {
    let at = |scheme: &str, host: &str, port: u16| {
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_string()
        };
        Some(format!("{scheme}://{host}:{port}/runner/v1/git"))
    };
    match target {
        wire::Target::Http { host, port } => at("http", host, *port),
        wire::Target::Https { host, port } => at("https", host, *port),
        #[cfg(unix)]
        wire::Target::Unix(_) => None,
        #[cfg(windows)]
        wire::Target::Pipe(_) => None,
    }
}

/// Why the runner could not be set up. The text is for a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartError(pub String);

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StartError {}

/// A line about the runner itself, for whoever reads its output.
pub(crate) fn note(text: &str) {
    eprintln!("worker: {text}");
}

pub(crate) fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A growing wait.
pub(crate) struct Backoff {
    first: Duration,
    most: Duration,
    next: Duration,
}

impl Backoff {
    pub fn new(first: Duration, most: Duration) -> Backoff {
        Backoff {
            first,
            most,
            next: first,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.next = self.first;
    }

    pub fn step(&mut self) -> Duration {
        let now = self.next;
        self.next = (now * 2).min(self.most);
        now
    }
}

/// Sleeps, but not past the moment `stop` is set.
pub(crate) fn pause(long: Duration, stop: &dyn Fn() -> bool) {
    let until = Instant::now() + long;
    while !stop() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        thread::sleep(left.min(Duration::from_millis(20)));
    }
}

/// What every thread of one runner shares.
pub(crate) struct Shared {
    pub config: Config,
    pub kernel: Kernel,
    pub workspaces: Workspaces,
    /// The kernel's saved code, for a runner with a data root of its own.
    pub remote: Option<Remote>,
    pub runtime: ScriptedRuntime,
    pub roles: Vec<agents::Role>,
    engine: OnceLock<ContainerEngine>,
    /// The name the kernel gave this runner.
    name: Mutex<String>,
    pub tasks: Mutex<BTreeMap<AttemptId, Arc<Task>>>,
    /// Attempts this process has finished with, so that a second delivery changes nothing.
    done: Mutex<BTreeSet<AttemptId>>,
    pub tickets: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
    stopping: AtomicBool,
}

impl Shared {
    pub fn name(&self) -> String {
        lock(&self.name).clone()
    }

    pub fn stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// The engine, connected at the first use.
    pub fn engine(&self) -> Result<&ContainerEngine, String> {
        if let Some(engine) = self.engine.get() {
            return Ok(engine);
        }
        let found = ContainerEngine::connect(
            self.config.engine.clone(),
            self.config.engine_data.clone(),
            &self.config.instance,
            Duration::from_secs(60),
        )
        .map_err(|e| e.to_string())?;
        Ok(self.engine.get_or_init(|| found))
    }

    pub(crate) fn backoff(&self) -> Backoff {
        Backoff::new(self.config.retry_first, self.config.retry_most)
    }

    pub(crate) fn finished(&self, attempt: AttemptId) {
        lock(&self.done).insert(attempt);
        lock(&self.tasks).remove(&attempt);
    }
}

pub struct Runner {
    shared: Arc<Shared>,
}

impl Runner {
    /// `runtime` plays the agent steps.
    pub fn new(config: Config, runtime: ScriptedRuntime) -> Result<Runner, StartError> {
        let kernel = Kernel::new(config.kernel.clone(), &config.token, config.claim_wait)
            .map_err(StartError)?;
        let roles = agents::roles().map_err(StartError)?;
        let repos = Repos::new(&config.data_root, config.git_limit);
        let remote = if config.own_code {
            let base = git_address(&config.kernel)
                .ok_or_else(|| StartError("code cannot be fetched over that address".into()))?;
            Some(Remote::new(repos.clone(), &base, &config.token))
        } else {
            None
        };
        Ok(Runner {
            shared: Arc::new(Shared {
                kernel,
                workspaces: Workspaces::new(repos),
                remote,
                runtime,
                roles,
                engine: OnceLock::new(),
                name: Mutex::new(String::new()),
                tasks: Mutex::new(BTreeMap::new()),
                done: Mutex::new(BTreeSet::new()),
                tickets: Mutex::new(BTreeMap::new()),
                stopping: AtomicBool::new(false),
                config,
            }),
        })
    }

    /// Works until `stop` is set. Steps still running then are stopped and not reported: the
    /// kernel sees their time run out and gives them out again.
    pub fn run(&self, stop: &Arc<AtomicBool>) {
        let shared = &self.shared;
        shared.stopping.store(false, Ordering::SeqCst);
        let watch = {
            let (shared, stop) = (Arc::clone(shared), Arc::clone(stop));
            thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(20));
                }
                shared.stopping.store(true, Ordering::SeqCst);
                for task in lock(&shared.tasks).values() {
                    task.give_up();
                }
            })
        };
        let mut threads: Vec<JoinHandle<()>> = Vec::new();
        if register(shared) && engine_ready(shared) {
            sweep(shared);
            threads.extend(deliver::leftovers(shared));
            let beat = Arc::clone(shared);
            threads.push(thread::spawn(move || keep_informed(&beat)));
            claim_loop(shared, &mut threads);
        }
        for thread in threads {
            let _ = thread.join();
        }
        let _ = watch.join();
    }
}

/// Registers, however long the kernel takes to answer. False when told to stop first.
fn register(shared: &Shared) -> bool {
    let mut wait = shared.backoff();
    while !shared.stopping() {
        let config = &shared.config;
        match shared.kernel.register(&config.labels, config.capacity) {
            Ok(name) => {
                *lock(&shared.name) = name;
                return true;
            }
            Err(why) => note(&format!("could not register yet: {why}")),
        }
        pause(wait.step(), &|| shared.stopping());
    }
    false
}

fn engine_ready(shared: &Shared) -> bool {
    let mut wait = shared.backoff();
    while !shared.stopping() {
        match shared.engine() {
            Ok(_) => return true,
            Err(why) => note(&why),
        }
        pause(wait.step(), &|| shared.stopping());
    }
    false
}

/// Removes what an earlier run of this runner left running. A runner that has just started
/// holds no step, so no container with its name has an owner, and one still running would go
/// on writing to a workspace that is about to be handed out again, even while the kernel still
/// counts that attempt as live.
fn sweep(shared: &Shared) {
    let removed = shared.engine().and_then(|engine| {
        for one in engine.list(None).map_err(|e| e.to_string())? {
            engine.remove(&one.id).map_err(|e| e.to_string())?;
        }
        Ok(())
    });
    if let Err(why) = removed {
        // The regular search for leftovers tries again.
        note(&why);
    }
}

fn claim_loop(shared: &Arc<Shared>, threads: &mut Vec<JoinHandle<()>>) {
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut number = 0_u64;
    let mut wait = shared.backoff();
    let mut lost = false;
    while !shared.stopping() {
        // After a failed call the kernel may have been restored, or may not know this
        // worker any more: say who we are again before asking.
        if lost {
            lost = !register(shared);
            continue;
        }
        // The same key until an answer arrives: an answer lost on the way is given again.
        let key = format!("claim-{}-{started}-{number}", shared.name());
        match shared
            .kernel
            .claim(&shared.name(), shared.config.claim_wait, &key)
        {
            Ok(found) => {
                number += 1;
                wait.reset();
                for assignment in found {
                    threads.extend(take(shared, assignment));
                }
                threads.retain(|t| !t.is_finished());
                // A kernel that answers at once with nothing must not be asked in a spin.
                pause(Duration::from_millis(20), &|| shared.stopping());
            }
            Err(why) => {
                note(&format!("asking for work did not work: {why}"));
                lost = true;
                pause(wait.step(), &|| shared.stopping());
            }
        }
    }
}

fn take(shared: &Arc<Shared>, assignment: Assignment) -> Option<JoinHandle<()>> {
    let attempt = assignment.attempt;
    if lock(&shared.done).contains(&attempt) {
        return None;
    }
    let task = {
        let mut tasks = lock(&shared.tasks);
        if tasks.contains_key(&attempt) {
            return None;
        }
        let about = task::about(&assignment);
        let task = Arc::new(Task::new(&shared.config.data_root, attempt, about));
        tasks.insert(attempt, Arc::clone(&task));
        task
    };
    // Told to stop while this was being taken: the others have been told already.
    if shared.stopping() {
        task.give_up();
    }
    let shared = Arc::clone(shared);
    Some(thread::spawn(move || {
        task::carry_out(&shared, &task, &assignment);
        shared.finished(attempt);
    }))
}

/// Heartbeats, and now and then the search for leftover containers.
fn keep_informed(shared: &Shared) {
    let mut wait = shared.backoff();
    let mut collected: Option<Instant> = None;
    while !shared.stopping() {
        let due = collected.is_none_or(|at| at.elapsed() >= shared.config.collect_every);
        if due && collect(shared) {
            collected = Some(Instant::now());
        }
        let next = if beat(shared) {
            wait.reset();
            shared.config.heartbeat
        } else {
            wait.step().min(shared.config.heartbeat)
        };
        pause(next, &|| shared.stopping());
    }
}

fn beat(shared: &Shared) -> bool {
    let (progress, running): (Vec<Progress>, Vec<AttemptId>) = {
        let tasks = lock(&shared.tasks);
        (
            tasks.values().map(|t| t.progress()).collect(),
            tasks.keys().copied().collect(),
        )
    };
    match shared.kernel.heartbeat(&shared.name(), &progress, &running) {
        Ok(stop) => {
            let tasks = lock(&shared.tasks);
            for attempt in stop.cancel.iter().chain(&stop.unwanted) {
                if let Some(task) = tasks.get(attempt) {
                    task.unwanted();
                }
            }
            true
        }
        Err(why) => {
            note(&format!("the kernel did not answer: {why}"));
            false
        }
    }
}

/// Removes containers of this installation that no task here owns and that the kernel does
/// not want. A container without this installation's labels is never listed, so never
/// touched. False when it could not be done.
fn collect(shared: &Shared) -> bool {
    let Ok(engine) = shared.engine() else {
        return false;
    };
    // The containers first, then the tasks: a task is noted before it makes a container.
    let Ok(listed) = engine.list(None) else {
        return false;
    };
    let orphans: Vec<_> = {
        let tasks = lock(&shared.tasks);
        listed
            .into_iter()
            .filter_map(|c| c.attempt.map(|a| (a, c.id)))
            .filter(|(a, _)| !tasks.contains_key(a))
            .collect()
    };
    if orphans.is_empty() {
        return true;
    }
    let asked: BTreeSet<AttemptId> = orphans.iter().map(|(a, _)| *a).collect();
    let asked: Vec<AttemptId> = asked.into_iter().collect();
    let Ok(stop) = shared.kernel.heartbeat(&shared.name(), &[], &asked) else {
        return false;
    };
    for (attempt, id) in orphans {
        if (stop.cancel.contains(&attempt) || stop.unwanted.contains(&attempt))
            && let Err(why) = engine.remove(&id)
        {
            note(&format!("{why} attempt={attempt}"));
        }
    }
    true
}

#[cfg(all(test, unix))]
mod t_engine;
#[cfg(all(test, unix))]
mod t_flow;
#[cfg(all(test, unix))]
mod t_kernel;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_of_git_is_on_the_workers_listener() {
        let at = |host: &str| git_address(&wire::Target::http(host, 7701)).unwrap();
        assert_eq!(at("kernel"), "http://kernel:7701/runner/v1/git");
        assert_eq!(at("::1"), "http://[::1]:7701/runner/v1/git");
    }

    #[test]
    fn the_wait_grows_to_a_limit_and_starts_again() {
        let mut wait = Backoff::new(Duration::from_millis(100), Duration::from_millis(350));
        let steps: Vec<u128> = (0..4).map(|_| wait.step().as_millis()).collect();
        assert_eq!(steps, [100, 200, 350, 350]);
        wait.reset();
        assert_eq!(wait.step().as_millis(), 100);
    }
}
