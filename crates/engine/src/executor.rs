//! The outbox executor (spec 04 section 13 phase 6, invariant 7): claims a due effect, calls
//! the adapter with a timeout and never under the engine lock, records the result, and then
//! feeds it back as `Command::EffectDone`. An effect runs at least once; its result is applied
//! exactly once, because the record is made once (`mark_done`) and the domain refuses a second
//! `EffectDone` for an effect that was applied.
//!
//! A crash at any point converges. Before the result is recorded: the claim is let go at the
//! next start and the effect runs again. After it is recorded and before it is applied: the
//! next start (or the next tick) applies the recorded result without running the effect.
//!
//! Modelled, for the merge queue, in `models/merge_queue.rs` (ADR 0004).

use crate::adapters::{AdapterError, RepoFile, SignInState, forge_ticket};
use crate::core::Core;
use crate::engine::Shared;
use domain::command::{AccountReading, Command, NewCredential, ProbeOutcome, ProbeSubject};
use domain::escalation::backoff;
use domain::manifest::ManifestFound;
use domain::model::credential::DueProbe;
use domain::model::effect::{Effect, EffectKind, EffectResult};
use domain::model::infra::IncidentKind;
use domain::names::{MANIFEST_DIR, PROJECT_MANIFEST};
use domain::time::{Span, Time};
use domain::types::{AccountId, CommitSha, EffectId, ForgeId, ProjectId, TicketId};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The kind of a credential the program signed in for itself.
const SIGN_IN_KIND: &str = "subscription";

/// What a call to the outside is about, for the calls that must not run beside themselves.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum CallKey {
    /// A call to a forge for one ticket: a later one (the close) must not be overtaken by an
    /// earlier one that timed out and is still running (the open).
    Ticket(TicketId),
    /// Any other action.
    Effect(EffectId),
    /// The question where `main` is, to one connection; the one asked after a merge found that
    /// the base moved is counted apart from the one the tick asks.
    Main(ForgeId, bool),
    /// The reading of one project's manifest file.
    Manifest(ProjectId),
    /// A reading of one account.
    Meter(AccountId),
    /// A probe of one sign-in, for one epoch of it: a call that never returns does not stand
    /// in the way of probing the credential that replaced its own.
    Probe(ProbeSubject, u64),
    /// A round of probes: one at a time, so that a probe found in flight is one that did not
    /// come back.
    ProbeRound,
}

/// The calls in flight.
pub(crate) type Calls = Arc<Mutex<BTreeSet<CallKey>>>;

/// The right to make one call: at most one call with a key is in flight, so a call that never
/// returns holds one thread and is not joined by more of the same, which would use up
/// `max_in_flight` and stop all other work. It is let go when the call's own thread returns,
/// not when the waiter gives up.
struct Hold {
    calls: Calls,
    key: CallKey,
}

impl Hold {
    /// Takes the right, or says it is taken.
    fn take(calls: &Calls, key: CallKey) -> Option<Hold> {
        let mut held = calls.lock().unwrap_or_else(PoisonError::into_inner);
        held.insert(key.clone()).then(|| Hold {
            calls: calls.clone(),
            key,
        })
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.key);
    }
}

/// What one step of the executor did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutboxStep {
    /// Nothing was due (or the engine is full of calls that have not returned).
    Idle,
    /// An effect ran, its result was recorded and applied.
    Executed,
    /// An effect did not give an answer; it will be tried again later.
    Retrying,
    /// A simulated crash was triggered here (a test hook); the engine is dead.
    Crashed,
}

/// Where a simulation can make the executor crash.
#[cfg(any(test, feature = "test-hooks"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrashPoint {
    /// The effect was claimed and not yet called.
    Claimed,
    /// The adapter answered and nothing was recorded.
    Called,
    /// The result is recorded and has not been applied.
    Recorded,
}

#[cfg(not(any(test, feature = "test-hooks")))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CrashPoint {
    Claimed,
    Called,
    Recorded,
}

/// How a call to the outside ended.
pub(crate) enum Timed<T> {
    Done(T),
    Late,
    Stopped,
    /// The call stopped with a panic, or its thread could not be made.
    Failed,
}

/// Runs `job` on its own thread and waits for it, at most the configured time. A call that
/// does not return keeps its thread until it does; while it does, it counts against
/// `max_in_flight`.
pub(crate) fn timed<T: Send + 'static>(
    shared: &Shared,
    job: impl FnOnce() -> T + Send + 'static,
) -> Timed<T> {
    let (tx, rx) = mpsc::channel();
    let counter = shared.in_flight.clone();
    counter.fetch_add(1, Ordering::SeqCst);
    let spawned = std::thread::Builder::new()
        .name("engine-call".to_string())
        .spawn({
            let counter = counter.clone();
            move || {
                let answer = catch_unwind(AssertUnwindSafe(job));
                counter.fetch_sub(1, Ordering::SeqCst);
                // The waiter may have given up; then nobody reads this.
                let _ = tx.send(answer);
            }
        });
    if spawned.is_err() {
        counter.fetch_sub(1, Ordering::SeqCst);
        return Timed::Failed;
    }
    let deadline = Instant::now() + shared.config.call_timeout;
    loop {
        if shared.stopping() {
            return Timed::Stopped;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Timed::Late;
        }
        match rx.recv_timeout(left.min(Duration::from_millis(20))) {
            Ok(Ok(value)) => return Timed::Done(value),
            Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Disconnected) => return Timed::Failed,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// One step: claim the next due effect, run it, record and apply its result.
pub(crate) fn step(shared: &Arc<Shared>) -> OutboxStep {
    if shared.dead() {
        return OutboxStep::Crashed;
    }
    if shared.in_flight.load(Ordering::SeqCst) >= shared.config.max_in_flight {
        return OutboxStep::Idle;
    }
    let now = shared.clock.now();
    let claimed = shared.lock().claim(now);
    let (effect, forge, unwanted) = match claimed {
        Ok(Some(found)) => (found.effect, found.forge, found.unwanted),
        Ok(None) => return OutboxStep::Idle,
        Err(e) => {
            shared.lock().note_incident(
                IncidentKind::Environment,
                "outbox-unreadable",
                &format!(
                    "The list of actions to carry out could not be read. {}",
                    e.plain()
                ),
                "",
                vec!["outbox".to_string()],
                now,
            );
            return OutboxStep::Idle;
        }
    };
    if shared.crash_here(CrashPoint::Claimed) {
        return OutboxStep::Crashed;
    }
    if let EffectKind::ProgramInstall { name, version } = &effect.kind {
        let (name, version) = (name.clone(), version.clone());
        return start_install(shared, effect, name, version);
    }
    if let Some(why) = unwanted {
        // Not carried out: the answer says so, and the domain ignores it for a closed ticket.
        return record_and_apply(shared, &effect, forge.as_ref(), EffectResult::Failed(why));
    }
    // A call to a connection whose sign-in is refused, or not looked at today, waits.
    let mut epoch = 0;
    if let Some(id) = &forge {
        let subject = ProbeSubject::Forge(id.clone());
        let (blocked, refused, current) = {
            let core = shared.lock();
            (
                core.state.sign_in_blocks(&subject, now),
                core.state.is_refused(&subject),
                core.state.probe_epoch(&subject),
            )
        };
        if blocked {
            let wait = if refused { REFUSED_WAIT } else { Span::ZERO };
            put_back(shared, effect.id, wait);
            return OutboxStep::Idle;
        }
        epoch = current;
    }
    let key = forge_ticket(&effect.kind).map_or(CallKey::Effect(effect.id), |ticket| {
        CallKey::Ticket(ticket.clone())
    });
    let Some(hold) = Hold::take(&shared.calls, key) else {
        // An earlier call for this has not returned: this one waits its turn.
        put_back(shared, effect.id, Span::ZERO);
        return OutboxStep::Idle;
    };
    let adapters = shared.adapters.clone();
    let kind: EffectKind = effect.kind.clone();
    let calling = forge.clone();
    let answer = timed(shared, move || {
        let _hold = hold;
        adapters.execute(calling.as_ref(), &kind)
    });
    let result = match answer {
        Timed::Done(Ok(result)) => {
            let mut core = shared.lock();
            core.answered(effect.id);
            core.heard_from(forge.as_ref(), shared.clock.now());
            result
        }
        Timed::Done(Err(AdapterError::Refused(why))) => {
            let mut core = shared.lock();
            core.answered(effect.id);
            core.heard_from(forge.as_ref(), shared.clock.now());
            EffectResult::Failed(why)
        }
        Timed::Done(Err(AdapterError::CredentialRefused(_))) => {
            shared.lock().answered(effect.id);
            if let Some(id) = &forge {
                refused_by(shared, id, epoch);
                put_back(shared, effect.id, REFUSED_WAIT);
                return OutboxStep::Retrying;
            }
            retry_later(shared, &effect, None);
            return OutboxStep::Retrying;
        }
        Timed::Done(Err(AdapterError::Unavailable(_))) | Timed::Late | Timed::Failed => {
            retry_later(shared, &effect, forge.as_ref());
            return OutboxStep::Retrying;
        }
        // The engine is stopping: the claim is let go at the next start.
        Timed::Stopped => return OutboxStep::Idle,
    };
    if shared.crash_here(CrashPoint::Called) {
        return OutboxStep::Crashed;
    }
    record_and_apply(shared, &effect, forge.as_ref(), result)
}

/// Installs on a thread of its own, so that the other actions go on beside it. The effect
/// stays claimed until the thread records what came of it. A stop of the engine cancels the
/// download and records nothing: the next start asks again from the beginning.
fn start_install(
    shared: &Arc<Shared>,
    effect: Effect,
    name: String,
    version: String,
) -> OutboxStep {
    let id = effect.id;
    let Some(hold) = Hold::take(&shared.calls, CallKey::Effect(id)) else {
        put_back(shared, id, Span::ZERO);
        return OutboxStep::Idle;
    };
    let own = shared.clone();
    let started = std::thread::Builder::new()
        .name("engine-install".to_string())
        .spawn(move || {
            let _hold = hold;
            install(&own, &effect, &name, &version);
        });
    match started {
        Ok(thread) => {
            shared.installs.thread(thread);
            OutboxStep::Executed
        }
        Err(_) => {
            put_back(shared, id, REFUSED_WAIT);
            OutboxStep::Retrying
        }
    }
}

fn install(shared: &Shared, effect: &Effect, name: &str, version: &str) {
    shared.installs.arrived(name, Some(0));
    let answer = catch_unwind(AssertUnwindSafe(|| {
        let mut progress = |bytes| shared.installs.arrived(name, Some(bytes));
        let host = &shared.adapters.host;
        host.install_program(name, version, &mut progress, &shared.stop)
    }));
    shared.installs.arrived(name, None);
    if shared.stopping() || shared.crash_here(CrashPoint::Called) {
        return;
    }
    let result = match answer {
        Ok(Ok(())) => EffectResult::Done,
        Ok(Err(
            AdapterError::Refused(why)
            | AdapterError::Unavailable(why)
            | AdapterError::CredentialRefused(why),
        )) => EffectResult::Failed(why),
        Err(_) => EffectResult::Failed("The program could not be installed.".to_string()),
    };
    record_and_apply(shared, effect, None, result);
}

/// The installs in hand: how far each has come, and their threads.
#[derive(Default)]
pub(crate) struct Installs {
    arrived: Mutex<BTreeMap<String, u64>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Installs {
    fn arrived(&self, name: &str, bytes: Option<u64>) {
        let mut arrived = self.arrived.lock().unwrap_or_else(PoisonError::into_inner);
        match bytes {
            Some(bytes) => arrived.insert(name.to_string(), bytes),
            None => arrived.remove(name),
        };
    }

    /// The bytes of a running install that have arrived.
    pub(crate) fn progress(&self, name: &str) -> Option<u64> {
        let arrived = self.arrived.lock().unwrap_or_else(PoisonError::into_inner);
        arrived.get(name).copied()
    }

    fn thread(&self, thread: JoinHandle<()>) {
        let mut threads = self.threads.lock().unwrap_or_else(PoisonError::into_inner);
        threads.retain(|t| !t.is_finished());
        threads.push(thread);
    }

    pub(crate) fn take_threads(&self) -> Vec<JoinHandle<()>> {
        std::mem::take(&mut self.threads.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// How long an action waits for a connection whose sign-in is refused.
const REFUSED_WAIT: Span = Span::from_minutes(1);

/// The forge said the credential itself is refused: the state hears it as a probe's answer.
fn refused_by(shared: &Shared, forge: &ForgeId, epoch: u64) {
    let command = Command::CredentialProbe {
        subject: ProbeSubject::Forge(forge.clone()),
        epoch,
        outcome: ProbeOutcome::Rejected,
    };
    let mut core = shared.lock();
    core.heard_from(Some(forge), shared.clock.now());
    // If this cannot be saved the next call hears the same.
    let _ = core.submit(command, shared.clock.now());
}

/// Puts an action back without counting a try: it was not carried out. It waits `at_least`,
/// and never less than the executor rests.
fn put_back(shared: &Shared, effect: EffectId, at_least: Span) {
    let rest = i64::try_from(shared.config.idle_wait.as_millis()).unwrap_or(250);
    let until = shared
        .clock
        .now()
        .plus(at_least)
        .max(shared.clock.now().plus(Span::from_millis(rest.max(1))));
    // If this fails the claim is let go at the next start.
    let _ = shared.lock().store.defer(effect, until);
}

fn record_and_apply(
    shared: &Shared,
    effect: &Effect,
    forge: Option<&ForgeId>,
    result: EffectResult,
) -> OutboxStep {
    let kind = effect.kind.clone();
    let base_moved = matches!(result, EffectResult::BaseMoved);
    let mut core = shared.lock();
    // One that is no longer wanted ends here without having been asked again.
    core.answered(effect.id);
    match core.store.mark_done(effect.id, &result) {
        Ok(true) => {
            if shared.crash_here(CrashPoint::Recorded) {
                return OutboxStep::Crashed;
            }
            // If this cannot be saved the recorded result stays, and the next tick applies it.
            let _ = core.apply_done(effect.id, result, shared.clock.now());
            drop(core);
            // Applying a result can queue more effects.
            shared.outbox.notify();
            if let (EffectKind::ForgeMerge(request), true) = (&kind, base_moved) {
                // The forge said the base moved: ask where `main` is now, so that the next
                // round is built on it and not on the old one.
                if let Some(forge) = forge {
                    ask_main(shared, request.project(), forge, true);
                }
            }
            OutboxStep::Executed
        }
        // Someone recorded it first: it was executed twice and counts once.
        Ok(false) => OutboxStep::Executed,
        Err(e) => {
            // The connection answered; it is the record that failed, so the connection is not
            // blamed and the action is carried out again later.
            put_off(&mut core, effect, shared.clock.now());
            core.note_incident(
                IncidentKind::Environment,
                "result-not-saved",
                &format!(
                    "An action was carried out but what came of it could not be saved, so it will be carried out again. {}",
                    e.plain()
                ),
                "",
                vec![format!("effect/{}", effect.id)],
                shared.clock.now(),
            );
            OutboxStep::Retrying
        }
    }
}

/// The call did not give an answer: try again later, with the backoff the domain decides
/// (30 seconds doubling to 30 minutes); after enough in a row, or too long without an answer
/// from the connection, one incident.
fn retry_later(shared: &Shared, effect: &Effect, forge: Option<&ForgeId>) {
    let now = shared.clock.now();
    let mut core = shared.lock();
    put_off(&mut core, effect, now);
    core.no_answer(effect.id, forge, effect.tries, now);
}

/// Counts the try and sets the time of the next one, with the growing wait.
fn put_off(core: &mut Core, effect: &Effect, now: Time) {
    let rule = core.state.policy().backoff.clone();
    let tries = effect.tries.saturating_add(1);
    // If this fails too, the claim is let go at the next start.
    let _ = core
        .store
        .retry_later(effect.id, now.plus(backoff(tries, &rule)));
}

/// The body of an executor thread.
pub(crate) fn run(shared: &Arc<Shared>) {
    while !shared.stopping() {
        match step(shared) {
            OutboxStep::Executed | OutboxStep::Retrying => {}
            OutboxStep::Idle => shared.outbox.wait(shared.config.idle_wait),
            OutboxStep::Crashed => return,
        }
    }
}

/// What the first phase of the tick does before it counts the tick (spec 04 section 13): asks
/// the forge of each project, on the configured interval, where `main` is, and tells the state
/// when it is not where the state has it. The calls are made outside the lock, one connection
/// after another; a connection that does not answer is skipped for the rest of the round, and
/// its silence counts toward its outage like the failed calls of its actions do.
pub(crate) fn poll_main(shared: &Shared) -> usize {
    let Some(every) = shared.config.main_every else {
        return 0;
    };
    let now = shared.clock.now();
    let due: Vec<(ProjectId, ForgeId)> = {
        let mut core = shared.lock();
        let asking: Vec<(ProjectId, ForgeId)> = core
            .state
            .projects()
            .values()
            .filter(|p| !p.removed)
            .map(|p| (p.id.clone(), p.forge.clone()))
            .filter(|(id, forge)| {
                core.main_polled.get(id).is_none_or(|last| {
                    // Less than nothing has passed when the clock was set back.
                    let passed = now.since(*last);
                    passed >= every || passed < Span::ZERO
                }) && core.may_ask(forge, now)
                    && !core
                        .state
                        .sign_in_blocks(&ProbeSubject::Forge(forge.clone()), now)
            })
            .collect();
        for (id, _) in &asking {
            core.main_polled.insert(id.clone(), now);
        }
        asking
    };
    let mut silent: BTreeSet<ForgeId> = BTreeSet::new();
    let mut moved = 0;
    for (project, forge_id) in due {
        if silent.contains(&forge_id) {
            continue;
        }
        match ask_main(shared, &project, &forge_id, false) {
            Asked::Moved => moved += 1,
            Asked::Same => {}
            Asked::Silent => {
                silent.insert(forge_id);
            }
            Asked::Stopped => return moved,
        }
    }
    moved
}

/// Reads the manifest file of every project whose `main` the state has and has not read it
/// at, and tells the state what is there (`Command::ManifestRead`). What was read is kept in
/// the state, so a restart between a merge and this reading loses nothing. A connection that
/// does not answer is asked again at a later tick. One that says no is one incident, and is
/// asked again after the interval `main` is asked at.
pub(crate) fn reload_manifests(shared: &Shared) {
    let now = shared.clock.now();
    let every = shared.config.main_every.unwrap_or(Span::from_secs(30));
    let due: Vec<(ProjectId, ForgeId, CommitSha)> = {
        let core = shared.lock();
        core.state
            .projects()
            .values()
            .filter(|p| !p.removed)
            .filter(|p| match core.manifest_refused.get(&p.id) {
                // Less than nothing has passed when the clock was set back.
                Some(last) => now.since(*last) >= every || now < *last,
                None => p.manifest_at != p.main,
            })
            .filter(|p| core.may_ask(&p.forge, now))
            .filter(|p| {
                let subject = ProbeSubject::Forge(p.forge.clone());
                !core.state.sign_in_blocks(&subject, now)
            })
            .filter_map(|p| {
                let main = p.main.clone().filter(|sha| *sha != CommitSha::zero())?;
                Some((p.id.clone(), p.forge.clone(), main))
            })
            .collect()
    };
    let mut silent: BTreeSet<ForgeId> = BTreeSet::new();
    for (project, forge_id, commit) in due {
        if silent.contains(&forge_id) {
            continue;
        }
        let Some(forge) = shared.adapters.forges.get(&forge_id).cloned() else {
            continue;
        };
        let Some(hold) = Hold::take(&shared.calls, CallKey::Manifest(project.clone())) else {
            continue;
        };
        let (asked, at) = (project.clone(), commit.clone());
        let subject = ProbeSubject::Forge(forge_id.clone());
        let epoch = shared.lock().state.probe_epoch(&subject);
        let answer = timed(shared, move || {
            let _hold = hold;
            let path = format!("{MANIFEST_DIR}/{PROJECT_MANIFEST}");
            forge.read_file(&asked, &at, &path)
        });
        match answer {
            Timed::Done(Ok(file)) => {
                let command = Command::ManifestRead {
                    project: project.clone(),
                    commit,
                    found: found(file),
                };
                let mut core = shared.lock();
                core.heard_from(Some(&forge_id), shared.clock.now());
                core.manifest_refused.remove(&project);
                // A write that fails is reported by the store's own path; the next tick
                // reads the file again.
                let _ = core.submit(command, shared.clock.now());
            }
            Timed::Done(Err(AdapterError::Refused(why))) => {
                note_file_refused(shared, &project, &forge_id, &why);
            }
            Timed::Done(Err(AdapterError::CredentialRefused(_))) => {
                refused_by(shared, &forge_id, epoch);
                silent.insert(forge_id);
            }
            Timed::Done(Err(AdapterError::Unavailable(_))) | Timed::Late | Timed::Failed => {
                shared
                    .lock()
                    .unreachable(Some(&forge_id), 0, shared.clock.now());
                silent.insert(forge_id);
            }
            Timed::Stopped => return,
        }
    }
}

/// The same incident as a file that cannot be used, so that it ends with the next good read.
fn note_file_refused(shared: &Shared, project: &ProjectId, forge: &ForgeId, why: &str) {
    let now = shared.clock.now();
    let mut core = shared.lock();
    core.heard_from(Some(forge), shared.clock.now());
    core.manifest_refused.insert(project.clone(), now);
    core.note_incident(
        IncidentKind::Environment,
        &format!("manifest:{project}"),
        &format!(
            "The settings file of {project} could not be read. The settings from before stay until it can be."
        ),
        why,
        vec![format!("project/{project}")],
        now,
    );
}

fn found(file: RepoFile) -> ManifestFound {
    match file {
        RepoFile::Missing => ManifestFound::Missing,
        RepoFile::File(content) => ManifestFound::parse(&content),
        RepoFile::Link => ManifestFound::unusable(
            "A link is where the file should be. Put the file itself there.",
        ),
        RepoFile::Folder => ManifestFound::unusable(
            "A folder is where the file should be, or the file has a file where its folder should be.",
        ),
        RepoFile::TooLarge => {
            ManifestFound::unusable("The file is larger than 64 KB, which is the most allowed.")
        }
    }
}

/// What came of asking a forge where `main` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// It told the state a `main` the state did not know.
    Moved,
    /// The state knew it, or the forge said no (an incident was recorded).
    Same,
    /// No answer: the connection counts one more failure.
    Silent,
    Stopped,
}

/// One question to one forge, made outside the lock; the answer goes in as a command.
fn ask_main(shared: &Shared, project: &ProjectId, forge_id: &ForgeId, after_merge: bool) -> Asked {
    let Some(forge) = shared.adapters.forges.get(forge_id).cloned() else {
        note_main_refused(
            shared,
            project,
            "there is no connection to the place it is kept",
        );
        return Asked::Same;
    };
    let asked = project.clone();
    let subject = ProbeSubject::Forge(forge_id.clone());
    let epoch = shared.lock().state.probe_epoch(&subject);
    let Some(hold) = Hold::take(&shared.calls, CallKey::Main(forge_id.clone(), after_merge)) else {
        // The last question to this connection has not come back. Its silence already counts
        // toward an outage, and the clock check of the tick reports it.
        return Asked::Silent;
    };
    match timed(shared, move || {
        let _hold = hold;
        forge.read_main(&asked)
    }) {
        Timed::Done(Ok(seen)) => {
            let mut core = shared.lock();
            core.heard_from(Some(forge_id), shared.clock.now());
            core.end_incident(&format!("main-refused:{project}"), shared.clock.now());
            // A `main` the state doubts is told again even when it is the one it has: that is how
            // the doubt ends.
            let known = core
                .state
                .project(project)
                .filter(|p| p.main_doubt.is_none())
                .and_then(|p| p.main.clone());
            if known.as_ref() == Some(&seen.commit) {
                return Asked::Same;
            }
            let command = Command::MainMoved {
                project: project.clone(),
                sha: seen.commit,
                tree: seen.tree,
            };
            match core.submit(command, shared.clock.now()) {
                Ok(_) => Asked::Moved,
                Err(_) => Asked::Same,
            }
        }
        Timed::Done(Err(AdapterError::Refused(why))) => {
            shared.lock().heard_from(Some(forge_id), shared.clock.now());
            note_main_refused(shared, project, &why);
            Asked::Same
        }
        Timed::Done(Err(AdapterError::CredentialRefused(_))) => {
            refused_by(shared, forge_id, epoch);
            Asked::Silent
        }
        Timed::Done(Err(AdapterError::Unavailable(_))) | Timed::Late | Timed::Failed => {
            shared
                .lock()
                .unreachable(Some(forge_id), 0, shared.clock.now());
            Asked::Silent
        }
        Timed::Stopped => Asked::Stopped,
    }
}

fn note_main_refused(shared: &Shared, project: &ProjectId, why: &str) {
    shared.lock().note_incident(
        IncidentKind::Environment,
        &format!("main-refused:{project}"),
        &format!("The place where changes are kept would not say where the latest version of {project} is."),
        why,
        vec![format!("project/{project}")],
        shared.clock.now(),
    );
}

/// Reads usage for every account and makes the probes that are due, then sends what was said
/// in as commands. The calls are made outside the lock.
pub(crate) fn poll_meters(shared: &Shared) -> usize {
    follow_sign_ins(shared);
    read_usage(shared) + poll_probes(shared)
}

/// Reads how much of each account is used.
pub(crate) fn read_usage(shared: &Shared) -> usize {
    let accounts: BTreeSet<AccountId> = {
        let core = shared.lock();
        let profiles = &core.state.policy().profiles;
        [
            &profiles.small,
            &profiles.standard,
            &profiles.large,
            &profiles.reviewer,
        ]
        .into_iter()
        .map(|s| s.account.clone())
        .chain(core.state.accounts().keys().cloned())
        .collect()
    };
    let mut sent = 0;
    for account in accounts {
        let runtime = shared.adapters.runtime.clone();
        let id = account.clone();
        let Some(hold) = Hold::take(&shared.calls, CallKey::Meter(account.clone())) else {
            continue;
        };
        let read = timed(shared, move || {
            let _hold = hold;
            runtime.usage(&id)
        });
        if let Timed::Done(Ok(reading)) = read {
            let command = Command::UsageReading(AccountReading { account, reading });
            if shared.lock().submit(command, shared.clock.now()).is_ok() {
                sent += 1;
            }
        }
    }
    sent
}

/// One probe, made outside the lock. None when the engine is stopping.
fn ask_probe(shared: &Shared, subject: &ProbeSubject, epoch: u64) -> Option<ProbeOutcome> {
    // The other side's words are not kept: they are not ours to write down.
    let unknown = |why: &str| Some(ProbeOutcome::Unknown(why.to_string()));
    let key = CallKey::Probe(subject.clone(), epoch);
    let Some(hold) = Hold::take(&shared.calls, key) else {
        // Said again, or a subject whose test hangs would block its work from the next day on.
        return unknown("it did not answer in time");
    };
    let answer = match subject {
        ProbeSubject::Account(id) => {
            let (runtime, id) = (shared.adapters.runtime.clone(), id.clone());
            timed(shared, move || {
                let _hold = hold;
                runtime.probe(&id)
            })
        }
        ProbeSubject::Forge(id) => {
            let forge = shared.adapters.forges.get(id).cloned();
            timed(shared, move || {
                let _hold = hold;
                match forge {
                    Some(forge) => forge.probe(),
                    None => Err(AdapterError::Refused("no connection".to_string())),
                }
            })
        }
    };
    match answer {
        Timed::Done(Ok(true)) => Some(ProbeOutcome::Passed),
        Timed::Done(Ok(false) | Err(AdapterError::CredentialRefused(_))) => {
            Some(ProbeOutcome::Rejected)
        }
        Timed::Done(Err(AdapterError::Unavailable(_))) => unknown("it could not be reached"),
        Timed::Done(Err(AdapterError::Refused(_))) => unknown("it cannot be tested"),
        Timed::Late => unknown("it did not answer in time"),
        Timed::Failed => unknown("the test stopped"),
        Timed::Stopped => None,
    }
}

/// Records a sign-in that was made, or forgets one that was ended.
pub(crate) fn follow_sign_ins(shared: &Shared) {
    let runtime = shared.adapters.runtime.clone();
    let Timed::Done(found) = timed(shared, move || runtime.sign_ins()) else {
        return;
    };
    for SignInState { account, signed_in } in found {
        let name = account.to_string();
        let mut core = shared.lock();
        let known = core.state.credentials().get(&name);
        let command = match signed_in {
            Some(new) if known.is_none_or(|c| c.fingerprint != new.fingerprint) => {
                Command::CredentialSet(Box::new(NewCredential {
                    name,
                    kind: SIGN_IN_KIND.to_string(),
                    subject: ProbeSubject::Account(account),
                    fingerprint: new.fingerprint,
                    expires_at: new.expires_at,
                    revoke_hint: new.revoke_hint,
                }))
            }
            None if known.is_some_and(|c| c.kind == SIGN_IN_KIND) => {
                Command::CredentialRemoved { name }
            }
            Some(_) | None => continue,
        };
        // A refusal is said by the command itself; the next look tries again.
        let _ = core.submit(command, shared.clock.now());
    }
}

/// Makes the probes the state says are due now (set, the first of a day, a minute after a
/// refusal) and tells it each answer, for the epoch it was asked for.
pub(crate) fn poll_probes(shared: &Shared) -> usize {
    let Some(_round) = Hold::take(&shared.calls, CallKey::ProbeRound) else {
        return 0;
    };
    let now = shared.clock.now();
    let due = shared.lock().state.probes_due(now);
    let mut sent = 0;
    for DueProbe { subject, epoch } in due {
        let Some(outcome) = ask_probe(shared, &subject, epoch) else {
            return sent;
        };
        let command = Command::CredentialProbe {
            subject,
            epoch,
            outcome,
        };
        if shared.lock().submit(command, shared.clock.now()).is_ok() {
            sent += 1;
        }
    }
    sent
}
