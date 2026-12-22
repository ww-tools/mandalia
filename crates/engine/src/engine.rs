//! The engine: one value that owns the state behind one writer, the store, the clock and the
//! adapters, and runs the loop around the pure domain (ADR 0001 point 3).

use crate::adapters::Adapters;
use crate::clock::Clock;
use crate::config::EngineConfig;
use crate::core::Core;
use crate::error::{EngineError, Result};
use crate::executor::{self, CrashPoint, OutboxStep};
use crate::phases::{Phase, PhaseReport, TickReport};
use domain::command::{Command, Refusal, RefusalCode, Reply};
use domain::policy::Policy;
use domain::state::State;
use domain::time::Span;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
#[cfg(test)]
use store::OutboxCounts;
use store::{ReplayRow, Store};

/// A flag threads can sleep on and be woken from.
pub(crate) struct Signal {
    flag: Mutex<bool>,
    cv: Condvar,
}

impl Signal {
    fn new() -> Signal {
        Signal {
            flag: Mutex::new(false),
            cv: Condvar::new(),
        }
    }

    pub(crate) fn notify(&self) {
        *self.flag.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.cv.notify_all();
    }

    /// Sleeps until notified or `limit` has passed.
    pub fn wait(&self, limit: Duration) {
        let guard = self.flag.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut guard, _) = self
            .cv
            .wait_timeout_while(guard, limit, |notified| !*notified)
            .unwrap_or_else(PoisonError::into_inner);
        *guard = false;
    }
}

pub(crate) struct Shared {
    core: Mutex<Core>,
    pub clock: Arc<dyn Clock>,
    pub adapters: Adapters,
    pub config: EngineConfig,
    pub stop: AtomicBool,
    pub installs: executor::Installs,
    dead: AtomicBool,
    pub in_flight: Arc<AtomicUsize>,
    /// The calls in flight that must not run beside themselves.
    pub calls: executor::Calls,
    pub outbox: Signal,
    ticker: Signal,
    meters: Signal,
    #[cfg(any(test, feature = "test-hooks"))]
    crash_at: Mutex<Option<CrashPoint>>,
}

impl Shared {
    pub fn lock(&self) -> MutexGuard<'_, Core> {
        self.core.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn dead(&self) -> bool {
        self.dead.load(Ordering::SeqCst)
    }

    /// True when the threads should stop: the engine is stopping or has crashed.
    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst) || self.dead()
    }

    /// A simulated crash at `point`, if one was asked for: the engine goes dead at once.
    #[cfg(any(test, feature = "test-hooks"))]
    pub(crate) fn crash_here(&self, point: CrashPoint) -> bool {
        let mut armed = self.crash_at.lock().unwrap_or_else(PoisonError::into_inner);
        if *armed == Some(point) {
            *armed = None;
            self.dead.store(true, Ordering::SeqCst);
            return true;
        }
        false
    }

    #[cfg(not(any(test, feature = "test-hooks")))]
    pub(crate) fn crash_here(&self, _point: CrashPoint) -> bool {
        false
    }
}

pub struct Engine {
    shared: Arc<Shared>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Engine {
    /// Starts the engine on an opened store: reads the state, applies the results of effects
    /// that were recorded and not applied, checks the invariants once, and starts the threads
    /// the configuration asks for. Effects that were being executed when the program last
    /// stopped run again (at least once); their claims were let go when the store opened.
    pub fn start(
        store: Store,
        clock: Arc<dyn Clock>,
        adapters: Adapters,
        config: EngineConfig,
    ) -> Result<Engine> {
        let now = clock.now();
        let mut core = Core::open(store, config.housekeeping, now)?;
        core.startup(now)?;
        let shared = Arc::new(Shared {
            core: Mutex::new(core),
            clock,
            adapters,
            config,
            stop: AtomicBool::new(false),
            installs: executor::Installs::default(),
            dead: AtomicBool::new(false),
            in_flight: Arc::new(AtomicUsize::new(0)),
            calls: executor::Calls::default(),
            outbox: Signal::new(),
            ticker: Signal::new(),
            meters: Signal::new(),
            #[cfg(any(test, feature = "test-hooks"))]
            crash_at: Mutex::new(None),
        });
        let engine = Engine {
            shared,
            threads: Mutex::new(Vec::new()),
        };
        engine.spawn_threads();
        Ok(engine)
    }

    fn spawn_threads(&self) {
        let mut handles = Vec::new();
        for n in 0..self.shared.config.executors {
            let shared = self.shared.clone();
            let built = std::thread::Builder::new()
                .name(format!("engine-outbox-{n}"))
                .spawn(move || executor::run(&shared));
            if let Ok(handle) = built {
                handles.push(handle);
            }
        }
        if let Some(every) = self.shared.config.tick_every {
            let shared = self.shared.clone();
            let built = std::thread::Builder::new()
                .name("engine-tick".to_string())
                .spawn(move || {
                    while !shared.stopping() {
                        shared.ticker.wait(every);
                        if shared.stopping() {
                            break;
                        }
                        run_tick(&shared);
                    }
                });
            if let Ok(handle) = built {
                handles.push(handle);
            }
        }
        // The meters have a thread of their own: a runtime that does not answer must not keep
        // an executor from carrying out effects.
        if let Some(every) = self.shared.config.meter_every {
            let shared = self.shared.clone();
            let built = std::thread::Builder::new()
                .name("engine-meters".to_string())
                .spawn(move || {
                    // Woken early for a probe that has fallen due; usage keeps its pace.
                    let mut usage_read: Option<Instant> = None;
                    while !shared.stopping() {
                        if usage_read.is_none_or(|at| at.elapsed() >= every) {
                            usage_read = Some(Instant::now());
                            executor::read_usage(&shared);
                        }
                        // A sign-in made meanwhile is recorded before its probe.
                        executor::follow_sign_ins(&shared);
                        executor::poll_probes(&shared);
                        shared.meters.wait(every);
                    }
                });
            if let Ok(handle) = built {
                handles.push(handle);
            }
        }
        *self.threads.lock().unwrap_or_else(PoisonError::into_inner) = handles;
    }

    fn alive(&self) -> Result<()> {
        if self.shared.stopping() {
            Err(EngineError::Stopped)
        } else {
            Ok(())
        }
    }

    /// Applies one command, writes what it changed, and only then answers. A refusal by the
    /// domain comes back as `Reply::Refused`, unchanged. When the write fails the state is read
    /// back from the records, nothing was done, and the error says so.
    pub fn submit(&self, command: Command) -> Result<Reply> {
        self.alive()?;
        let at = self.shared.clock.now();
        let reply = self.shared.lock().submit(command, at);
        self.shared.outbox.notify();
        reply
    }

    /// Like `submit` for a request with a key: the same key and request again gives the first
    /// answer and does nothing; the same key with another request is `KeyConflict`.
    pub fn submit_keyed(&self, key: &str, command: Command) -> Result<Reply> {
        self.alive()?;
        let at = self.shared.clock.now();
        let reply = self.shared.lock().submit_keyed(key, command, at);
        self.shared.outbox.notify();
        reply
    }

    /// Gives the engine the policy of these settings, every setting included: for the start,
    /// when nothing is running yet that a setting could disturb. The policy goes in through
    /// `Command::SetPolicy`; nothing is sent when it is the one the engine already has. A
    /// setting that makes no policy is refused, in words that name the key.
    pub fn load_settings(&self, settings: &config::Config) -> Result<Reply> {
        self.set_policy_from(settings, |_| config::policy_of(settings))
    }

    /// Gives a running engine the policy of changed settings. A setting whose definition says it
    /// needs a restart keeps the value the engine runs with until the next start; every other
    /// setting reaches the engine at once.
    pub fn reload_settings(&self, settings: &config::Config) -> Result<Reply> {
        self.set_policy_from(settings, |running| config::live_policy(settings, running))
    }

    fn set_policy_from(
        &self,
        settings: &config::Config,
        make: impl FnOnce(&Policy) -> std::result::Result<Policy, Vec<config::Problem>>,
    ) -> Result<Reply> {
        self.alive()?;
        let at = self.shared.clock.now();
        let mut core = self.shared.lock();
        let running = core.state.policy().clone();
        let wanted = match make(&running) {
            Ok(wanted) => wanted,
            Err(problems) => {
                let first = problems
                    .first()
                    .map_or_else(String::new, ToString::to_string);
                return Ok(Reply::Refused(Refusal::new(
                    RefusalCode::InvalidPolicy,
                    first,
                )));
            }
        };
        // The backup settings are not part of the policy: they go to housekeeping.
        let every = Span::from_hours(settings.backup.every_hours.into());
        let kept = usize::try_from(settings.backup.keep).unwrap_or(usize::MAX);
        if wanted == running {
            core.set_backups(every, kept);
            return Ok(Reply::Done);
        }
        let reply = core.submit(Command::SetPolicy(Box::new(wanted)), at)?;
        if !matches!(reply, Reply::Refused(_)) {
            core.set_backups(every, kept);
        }
        Ok(reply)
    }

    /// One tick: every phase in its own failure boundary. A phase that fails records one
    /// incident and the others still run.
    pub fn tick(&self) -> TickReport {
        run_tick(&self.shared)
    }

    /// One step of the outbox executor, on the calling thread (for simulations, and for
    /// tests that want no threads).
    pub fn run_outbox_once(&self) -> OutboxStep {
        executor::step(&self.shared)
    }

    /// The bytes that have arrived of an install of this program that is running now.
    pub fn program_progress(&self, name: &str) -> Option<u64> {
        self.shared.installs.progress(name)
    }

    /// Reads usage and makes the probes that are due once, on the calling thread.
    pub fn poll_meters(&self) -> usize {
        executor::poll_meters(&self.shared)
    }

    /// Reads the state under the lock. Keep `f` short.
    pub fn read<R>(&self, f: impl FnOnce(&State) -> R) -> R {
        f(&self.shared.lock().state)
    }

    /// Reads the store (events, spend, backups) under the lock. Keep `f` short.
    pub fn read_store<R>(&self, f: impl FnOnce(&Store) -> R) -> R {
        f(&self.shared.lock().store)
    }

    #[cfg(test)]
    pub(crate) fn outbox_counts(&self) -> Result<OutboxCounts> {
        self.shared
            .lock()
            .store
            .outbox_counts()
            .map_err(EngineError::Unreadable)
    }

    /// What the last tick did.
    pub fn last_tick(&self) -> Option<TickReport> {
        self.shared.lock().last_tick.clone()
    }

    /// The inputs of the last ticks since the engine started, oldest first. An incident
    /// names a range of ticks inside this.
    pub fn recent_inputs(&self) -> Vec<ReplayRow> {
        self.shared.lock().recent()
    }

    /// Stops the threads and waits for them. Calls in flight are abandoned; their effects
    /// run again at the next start. Safe to call twice.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.outbox.notify();
        self.shared.ticker.notify();
        self.shared.meters.notify();
        let handles: Vec<JoinHandle<()>> =
            std::mem::take(&mut *self.threads.lock().unwrap_or_else(PoisonError::into_inner));
        // A thread that stopped with a panic has nothing more to say.
        for handle in handles {
            let _ = handle.join();
        }
        // Only now: an executor thread may have been starting one.
        for handle in self.shared.installs.take_threads() {
            let _ = handle.join();
        }
    }

    #[cfg(test)]
    /// True once `stop` was called or a simulated crash happened.
    pub(crate) fn is_stopped(&self) -> bool {
        self.shared.stopping()
    }

    /// Makes the phase fail the next time it runs (until cleared).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn fail_phase(&self, hook: Option<(Phase, crate::core::FailMode)>) {
        self.shared.lock().fail_phase = hook;
    }

    /// Makes the next command stop with a panic half way through its change to the state.
    #[cfg(test)]
    pub(crate) fn panic_in_next_command(&self) {
        self.shared.lock().panic_in_commit = true;
    }

    /// Makes the next save fail at its `n`th statement (see the store's hook).
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn fail_save_at(&self, n: Option<usize>) {
        self.shared.lock().store.fail_at_statement(n);
    }

    /// Waits for calls that were given up on to come back, which is when the next one
    /// for the same thing may be made.
    #[cfg(test)]
    pub(crate) fn wait_for_calls(&self) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while self.shared.in_flight.load(Ordering::SeqCst) > 0 {
            assert!(
                std::time::Instant::now() < until,
                "a call did not come back"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Makes recording the result of an action fail until turned off (see the store's hook).
    #[cfg(test)]
    pub(crate) fn fail_recording_results(&self, fail: bool) {
        self.shared.lock().store.fail_recording_results(fail);
    }

    /// Makes the executor crash the next time it reaches `point`.
    #[cfg(any(test, feature = "test-hooks"))]
    pub fn crash_at(&self, point: Option<CrashPoint>) {
        *self
            .shared
            .crash_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = point;
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_tick(shared: &Shared) -> TickReport {
    let at = shared.clock.now();
    let mut phases = Vec::new();
    if shared.stopping() {
        return TickReport {
            tick: shared.lock().state.tick_number(),
            at,
            phases,
        };
    }
    for phase in Phase::ALL {
        let started = Instant::now();
        if phase == Phase::Ingest {
            // The forge is asked outside the lock; what it says goes in as commands.
            executor::poll_main(shared);
            executor::reload_manifests(shared);
        }
        let outcome = shared.lock().run_phase(phase, at);
        if phase == Phase::Outbox {
            shared.outbox.notify();
        }
        phases.push(PhaseReport {
            phase,
            outcome,
            took: started.elapsed(),
        });
    }
    let mut core = shared.lock();
    core.watch_outages(at);
    core.capture_incidents(at);
    if !core.state.probes_due(at).is_empty() {
        shared.meters.notify();
    }
    let report = TickReport {
        tick: core.state.tick_number(),
        at,
        phases,
    };
    core.last_tick = Some(report.clone());
    report
}
