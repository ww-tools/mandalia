//! `apply`: the single entry that changes the state (ADR 0001). One command in, one reply
//! out, never a panic: every "cannot happen" is a refusal or an incident. A refused
//! command changes nothing (each handler checks before it writes).
//!
//! The tick is also here as separate public phase functions, so the engine can run
//! each inside its own failure boundary (L4); `Command::Tick` runs them all in order.

pub(crate) mod attempts;
pub(crate) mod budget;
pub(crate) mod credentials;
pub(crate) mod drafts;
mod effects;
mod garbage;
mod onboard;
mod programs;
mod projects;
mod prune;
pub(crate) mod reports;
pub(crate) mod retry;
pub(crate) mod runs;
mod schedules;
pub(crate) mod scheduling;
mod services;
mod telemetry;
mod tick;
pub(crate) mod tickets;
mod work;

use crate::command::{Command, Refusal, RefusalCode, Reply};
use crate::state::State;
use crate::time::Time;

#[cfg(test)]
pub(crate) use garbage::wanted_workspaces;
pub use tick::{
    advance_phase, begin_tick, expire, garbage, invariants_phase, schedule, services_and_schedules,
};

pub(crate) use drafts::decide as decide_without_ticket;
pub(crate) use drafts::request_ticket;
pub(crate) use tickets::park_ticket;

/// Result of a handler: the reply, or the reason it refused.
pub(crate) type Handled = Result<Reply, Refusal>;

pub(crate) fn refuse<T>(code: RefusalCode, message: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal::new(code, message))
}

/// Applies one command. This is the only function that changes a `State`.
pub fn apply(state: &mut State, command: Command, now: Time) -> Reply {
    // Time never runs backwards inside a state: a clock that jumped back must not shorten a
    // lease, move a deadline earlier or put an event before the one it follows.
    let now = now.max(state.clock());
    let clock_before = state.set_clock(now);
    let handled = match command {
        Command::AddProject(new) => projects::add(state, *new, now),
        Command::RemoveProject { project } => projects::remove(state, &project, now),
        Command::SetManifest { project, manifest } => {
            projects::set_manifest(state, &project, *manifest, now)
        }
        Command::ManifestRead {
            project,
            commit,
            found,
        } => projects::manifest_read(state, &project, &commit, found, now),
        Command::CreateTicket(new) => tickets::create(state, *new, now),
        Command::CancelTicket { ticket } => tickets::cancel(state, &ticket, now),
        Command::AnswerQuestion {
            ticket,
            choice,
            note,
        } => tickets::answer(state, &ticket, choice, &note, now),
        Command::RestartTicket {
            ticket,
            body,
            criteria,
        } => tickets::restart(state, &ticket, body, criteria, now),
        Command::Approve { step, approved } => runs::approve(state, &step, approved, now),
        Command::Pause => projects::set_paused(state, true, now),
        Command::Resume => projects::set_paused(state, false, now),
        Command::StartRun { project, pipeline } => {
            runs::start_project_run(state, &project, &pipeline, now)
        }
        Command::StartProbe {
            project,
            env,
            checks,
        } => runs::start_probe_run(state, &project, *env, checks, now),
        Command::CreateDraft { project, text } => drafts::create(state, &project, &text, now),
        Command::ReviseDraft { draft, text } => drafts::revise(state, draft, &text, now),
        Command::StartDraft { draft } => drafts::start(state, draft, now),
        Command::DropDraft { draft } => drafts::discard(state, draft, now),
        Command::StartOnboard { project } => onboard::start(state, &project, now),
        Command::AcceptOnboard { project, text } => onboard::accept(state, &project, text, now),
        Command::SetService { id, enabled } => services::set_enabled(state, &id, enabled, now),
        Command::SetSchedule { id, enabled } => schedules::set_enabled(state, &id, enabled, now),
        Command::SetPolicy(policy) => projects::set_policy(state, *policy, now),
        Command::ClearIncident { incident } => projects::clear_incident(state, &incident, now),
        Command::EndIncident { fingerprint } => {
            projects::mend(state, &fingerprint, now);
            Ok(Reply::Done)
        }
        Command::RecordIncident(new) => projects::record_incident(state, *new, now),
        Command::CaptureReplay { incident, range } => {
            projects::capture_replay(state, &incident, range)
        }
        Command::ImportBacklog { project, tickets } => {
            tickets::import(state, &project, tickets, now)
        }
        Command::RunnerRegister(new) => attempts::register(state, new, now),
        Command::RunnerClaim { runner } => attempts::claim(state, &runner, now),
        Command::RunnerHeartbeat {
            runner,
            progress,
            running,
        } => attempts::heartbeat(state, &runner, &progress, &running, now),
        Command::RunnerReport {
            runner,
            attempt,
            report,
        } => reports::handle(state, &runner, &attempt, *report, now),
        Command::EffectDone { effect, result } => effects::done(state, &effect, result, now),
        Command::MainMoved { project, sha, tree } => {
            projects::main_moved(state, &project, sha, tree, now)
        }
        Command::UsageReading(reading) => budget::reading(state, reading, now),
        Command::CredentialSet(new) => credentials::set(state, *new, now),
        Command::CredentialRemoved { name } => credentials::removed(state, &name, now),
        Command::InstallProgram {
            name,
            version,
            terms,
        } => programs::install(state, name, version, &terms, now),
        Command::AcceptTerms { option, digest } => {
            credentials::accept_terms(state, &option, &digest, now)
        }
        Command::CredentialProbe {
            subject,
            epoch,
            outcome,
        } => credentials::probe(state, &subject, epoch, &outcome, now),
        Command::ServiceObserved {
            service,
            healthy,
            commit,
        } => services::observe(state, &service, healthy, commit.as_ref(), now),
        Command::Prune => prune::prune(state, now),
        Command::Tick => tick::tick(state, now),
        #[cfg(any(test, feature = "test-hooks"))]
        Command::InjectStuckHold { ticket } => tick::inject_stuck_hold(state, &ticket, now),
    };
    match handled {
        Ok(reply) => reply,
        Err(refusal) => {
            state.set_clock_back(clock_before);
            Reply::Refused(refusal)
        }
    }
}
