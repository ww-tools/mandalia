//! The outbox executor (spec 04 section 13 phase 6, invariant 7): claims a due effect, calls
//! the adapter with a timeout and never under the engine lock, records the result, and then
//! feeds it back as `Command::EffectDone`. An effect runs at least once; its result is applied
//! exactly once, because the record is made once (`mark_done`) and the domain refuses a second
//! `EffectDone` for an effect that was applied.
//!
//! A crash at any point converges. Before the result is recorded: the claim is let go at the
//! next start and the effect runs again. After it is recorded and before it is applied: the
//! next start (or the next tick) applies the recorded result without running the effect.

use crate::adapters::{AdapterError, forge_ticket};
use crate::core::Core;
use crate::engine::Shared;
use domain::command::{AccountReading, Command, ProbeSubject};
use domain::escalation::backoff;
use domain::model::effect::{Effect, EffectKind, EffectResult};
use domain::model::infra::IncidentKind;
use domain::time::{Span, Time};
use domain::types::{AccountId, EffectId, ForgeId, ProjectId, TicketId};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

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
    /// A reading or a probe of one account.
    Meter(AccountId),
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
pub(crate) fn step(shared: &Shared) -> OutboxStep {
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
    if let Some(why) = unwanted {
        // Not carried out: the answer says so, and the domain ignores it for a closed ticket.
        return record_and_apply(shared, &effect, forge.as_ref(), EffectResult::Failed(why));
    }
    let key = forge_ticket(&effect.kind).map_or(CallKey::Effect(effect.id), |ticket| {
        CallKey::Ticket(ticket.clone())
    });
    let Some(hold) = Hold::take(&shared.calls, key) else {
        // An earlier call for this has not returned: this one waits its turn.
        wait_its_turn(shared, effect.id);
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
            shared.lock().heard_from(forge.as_ref());
            result
        }
        Timed::Done(Err(AdapterError::Refused(why))) => {
            shared.lock().heard_from(forge.as_ref());
            EffectResult::Failed(why)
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

/// Puts an action back without counting a try: it was not carried out.
fn wait_its_turn(shared: &Shared, effect: EffectId) {
    let wait = i64::try_from(shared.config.idle_wait.as_millis()).unwrap_or(250);
    let until = shared.clock.now().plus(Span::from_millis(wait.max(1)));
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
    core.unreachable(forge, effect.tries, now);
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
pub(crate) fn run(shared: &Shared) {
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
            .map(|p| (p.id.clone(), p.forge.clone()))
            .filter(|(id, forge)| {
                core.main_polled.get(id).is_none_or(|last| {
                    // Less than nothing has passed when the clock was set back.
                    let passed = now.since(*last);
                    passed >= every || passed < Span::ZERO
                }) && core.may_ask(forge, now)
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
            core.heard_from(Some(forge_id));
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
            shared.lock().heard_from(Some(forge_id));
            note_main_refused(shared, project, &why);
            Asked::Same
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

/// Reads usage for every account, and probes the credentials that were rejected, then sends
/// the readings in as commands. The calls are made outside the lock.
pub(crate) fn poll_meters(shared: &Shared) -> usize {
    let accounts: BTreeMap<AccountId, bool> = {
        let core = shared.lock();
        let profiles = &core.state.policy().profiles;
        let mut found: BTreeMap<AccountId, bool> = [
            &profiles.small,
            &profiles.standard,
            &profiles.large,
            &profiles.reviewer,
        ]
        .into_iter()
        .map(|s| (s.account.clone(), true))
        .collect();
        for (id, account) in core.state.accounts() {
            found.insert(id.clone(), account.usage.credential_ok);
        }
        found
    };
    let mut sent = 0;
    for (account, credential_ok) in accounts {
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
            let command = Command::UsageReading(AccountReading {
                account: account.clone(),
                reading,
            });
            if shared.lock().submit(command, shared.clock.now()).is_ok() {
                sent += 1;
            }
        }
        if !credential_ok
            && let Some(hold) = Hold::take(&shared.calls, CallKey::Meter(account.clone()))
        {
            let runtime = shared.adapters.runtime.clone();
            let id = account.clone();
            let probed = timed(shared, move || {
                let _hold = hold;
                runtime.probe(&id)
            });
            if let Timed::Done(Ok(ok)) = probed {
                let command = Command::CredentialProbe {
                    subject: ProbeSubject::Account(account),
                    ok,
                };
                if shared.lock().submit(command, shared.clock.now()).is_ok() {
                    sent += 1;
                }
            }
        }
    }
    sent
}
