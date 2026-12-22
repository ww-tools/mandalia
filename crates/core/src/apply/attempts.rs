//! Runners, leases and attempts: register, claim, heartbeat, and the one way an attempt
//! ends (spec 03 section 6; spec 04 section 3).

use super::{Handled, budget, refuse, scheduling, telemetry, work};
use crate::brief::brief_of;
use crate::command::{AgentEnd, AgentReport, Assignment, NewRunner, RefusalCode, Reply, Report};
use crate::model::account::SpendRow;
use crate::model::attempt::{
    Attempt, AttemptState, BlockedDetail, Markers, NewAttempt, Outcome, WorkDetail,
};
use crate::model::event::{Actor, EventKind};
use crate::model::infra::{IncidentKind, Runner};
use crate::model::run::{Executor, StepState};
use crate::model::ticket::{Ticket, TicketKind, TicketState};
use crate::pipeline::{self, Facts};
use crate::state::State;
use crate::time::{Money, Time};
use crate::types::{AttemptId, Profile, RunnerId, StepId, TicketId};
use serde_json::json;

/// The most steps one claim leases (or ends as unbuildable).
const CLAIM_LIMIT: usize = 64;

pub(super) fn register(state: &mut State, new: NewRunner, now: Time) -> Handled {
    if new.capacity == 0 {
        return refuse(
            RefusalCode::InvalidRequest,
            "a runner needs a capacity of at least 1",
        );
    }
    let runner = Runner {
        id: new.id.clone(),
        labels: new.labels,
        capacity: new.capacity,
        modes: new.modes,
        holds_credentials: new.holds_credentials,
        last_seen: now,
    };
    state.put_runner(new.id.clone(), runner);
    state.emit(
        &format!("runner/{}", new.id),
        EventKind::RunnerRegistered,
        json!({}),
        Actor::Runner(new.id),
        now,
    );
    Ok(Reply::Done)
}

/// A runner asks for work: every assignment is made in this apply, with its lease.
pub(super) fn claim(state: &mut State, runner: &RunnerId, now: Time) -> Handled {
    let Some(r) = state.runner_mut(runner) else {
        return refuse(
            RefusalCode::UnknownRunner,
            format!("no runner {runner}; register first"),
        );
    };
    r.last_seen = now;
    let mut assignments = Vec::new();
    for _ in 0..CLAIM_LIMIT {
        let Some(step) = scheduling::next_for(state, runner, now) else {
            break;
        };
        match lease_attempt(state, runner, &step, now) {
            Ok(assignment) => {
                // Something was dispatched: the ticks without a dispatch start again (L3).
                state.meta_mut().stall_streak = 0;
                assignments.push(assignment);
            }
            // A step that cannot be built into work would head the queue for ever: it ends
            // here, with an incident, and the claim goes on to the next one (L3).
            Err(refusal) => fail_unbuildable(state, &step, &refusal.message, now),
        }
    }
    // Something was dispatched: the stall check counts ticks in which nothing was (L3).
    if !assignments.is_empty() {
        state.meta_mut().stall_streak = 0;
    }
    Ok(Reply::Assignments(assignments))
}

/// A step the kernel cannot turn into work (a `gates` step in a pipeline with no ticket, a
/// review with no verified head) ends here: it fails, one incident says why, and the ticket
/// parks or the run settles. It never stays `ready` with nobody able to take it.
pub(crate) fn fail_unbuildable(state: &mut State, step_id: &StepId, why: &str, now: Time) {
    let Some(step) = state.step_mut(step_id) else {
        return;
    };
    step.state = StepState::Failed;
    let run = step.run;
    state.meta_mut().holds.remove(step_id);
    state.open_incident(
        IncidentKind::Invariant,
        &format!("unbuildable:{step_id}"),
        &format!("step {step_id} cannot be given to a runner: {why}"),
        vec![format!("step/{step_id}")],
        now,
    );
    match state.run_ticket(&run) {
        Some(ticket) => super::park_ticket(
            state,
            &ticket,
            &format!("a step could not be built: {why}"),
            Vec::new(),
            now,
        ),
        None => super::runs::settle_run(state, &run, now),
    }
}

/// Grants a lease on a step to a runner: the attempt and its assignment are made together.
pub(crate) fn lease_attempt(
    state: &mut State,
    runner: &RunnerId,
    step_id: &StepId,
    now: Time,
) -> Result<Assignment, crate::command::Refusal> {
    let built = work::build(state, step_id)?;
    let Some(step) = state.step(step_id).cloned() else {
        return refuse(RefusalCode::UnknownStep, format!("no step {step_id}"));
    };
    let Some(run) = state.run(&step.run).cloned() else {
        return refuse(RefusalCode::UnknownRun, format!("no run {}", step.run));
    };
    if state.live_attempt_of(step_id).is_some() || step.state != StepState::Ready {
        return refuse(
            RefusalCode::WrongState,
            format!("{step_id} is not ready for a lease"),
        );
    }
    if let (Some(ticket), true) = (&run.ticket, built.work.has_workspace()) {
        state
            .meta_mut()
            .workspaces
            .entry(ticket.clone())
            .or_default();
    }
    let id = state.meta_mut().counters.take_attempt();
    let settings = built.agent.as_ref().map(|(role, profile)| {
        (
            state.policy().settings_for(*role, *profile).account.clone(),
            *profile,
        )
    });
    let attempt = Attempt::lease(NewAttempt {
        id,
        step: *step_id,
        run: step.run,
        ticket: run.ticket.clone(),
        project: run.project.clone(),
        runner: runner.clone(),
        account: settings.as_ref().map(|(account, _)| account.clone()),
        profile: settings.as_ref().map(|(_, profile)| *profile),
        role: built.agent.as_ref().map(|(role, _)| *role),
        brief: built
            .agent
            .as_ref()
            .map_or_else(String::new, |(role, _)| brief_of(*role)),
        kernel_version: env!("CARGO_PKG_VERSION").to_string(),
        now,
        lease_ttl: state.policy().timeouts.lease_ttl,
        hard_timeout: step.timeout,
        no_progress_timeout: step.no_progress_timeout,
    });
    let (lease_expires, hard_deadline) = (
        attempt.lease_expires().unwrap_or(now),
        attempt.hard_deadline().unwrap_or(now),
    );
    state.put_attempt(id, attempt);
    if let Some(s) = state.step_mut(step_id) {
        s.state = StepState::Leased;
        s.attempts.push(id);
        s.not_before = None;
    }
    state.meta_mut().holds.remove(step_id);
    state.emit(
        &format!("run/{}", step.run),
        EventKind::AttemptLeased,
        json!({ "attempt": id.to_string(), "step": step_id.to_string() }),
        Actor::Kernel,
        now,
    );
    Ok(Assignment {
        attempt: id,
        step: *step_id,
        run: step.run,
        ticket: run.ticket,
        project: run.project,
        lease_expires,
        hard_deadline,
        no_progress_timeout: step.no_progress_timeout,
        weight: step.weight,
        work: built.work,
    })
}

/// Renews the leases of what a runner says it is running, takes its progress markers, and
/// answers with the attempts it must stop: cancelled ones and ones the kernel no longer wants.
pub(super) fn heartbeat(
    state: &mut State,
    runner: &RunnerId,
    progress: &[(AttemptId, Markers)],
    running: &[AttemptId],
    now: Time,
) -> Handled {
    let Some(r) = state.runner_mut(runner) else {
        return refuse(
            RefusalCode::UnknownRunner,
            format!("no runner {runner}; register first"),
        );
    };
    r.last_seen = now;
    let until = now.plus(state.policy().timeouts.lease_ttl);
    for id in running {
        if !wanted(state, runner, id) {
            continue;
        }
        if let Some(a) = state.attempt_mut(id) {
            // A renewal is not progress (L30): only `observe` moves `last_progress`.
            let _ = a.renew_lease(until);
            let _ = a.start(now);
        }
        if let Some(step) = state.attempt(id).map(|a| a.step)
            && let Some(s) = state.step_mut(&step)
            && s.state == StepState::Leased
        {
            s.state = StepState::Running;
        }
    }
    for (id, markers) in progress {
        if state
            .attempt(id)
            .is_some_and(|a| &a.runner == runner && a.is_live())
            && let Some(a) = state.attempt_mut(id)
        {
            let _ = a.observe(*markers, now);
        }
    }
    // The ceiling holds at any time, not only when an attempt ends.
    for (id, _) in progress {
        let Some(ticket) = state
            .attempt(id)
            .filter(|a| &a.runner == runner && a.is_live())
            .and_then(|a| a.ticket.clone())
        else {
            continue;
        };
        if over_cost_ceiling(state, &ticket) {
            park_over_ceiling(state, &ticket, now);
        }
    }
    let stop = running
        .iter()
        .filter(|id| !wanted(state, runner, id))
        .copied()
        .collect();
    Ok(Reply::Cancellations(stop))
}

/// True while the runner holds the attempt and the kernel wants it to go on.
fn wanted(state: &State, runner: &RunnerId, id: &AttemptId) -> bool {
    state
        .attempt(id)
        .is_some_and(|a| &a.runner == runner && a.is_live() && !a.cancel)
}

/// Ends an attempt and records everything that is the same for every outcome: its cost, its
/// spend row, the ticket's cost and the usage readings it carried. Returns false when the
/// attempt was already finished (so a repeat changes nothing).
fn record_finish(
    state: &mut State,
    id: &AttemptId,
    outcome: Outcome,
    report: Option<&Report>,
    now: Time,
) -> bool {
    let Some(attempt) = state.attempt_mut(id) else {
        return false;
    };
    let ran = matches!(attempt.state, AttemptState::Running(_));
    // Read before the end: a finished attempt shows nothing any more.
    let seen = attempt.seen();
    if attempt.finish(now, outcome).is_err() {
        return false;
    }
    // Without the agent's report it is charged what was seen.
    attempt.cost = seen.cost.max(Money::ZERO);
    attempt.tokens_in = seen.tokens_in;
    attempt.tokens_out = seen.tokens_out;
    // A step that never ran cost nothing; one that ran without saying is not known.
    attempt.cost_known = !(ran && attempt.role.is_some()) || seen.cost_known;
    let mut readings = Vec::new();
    if let Some(Report::Agent(agent)) = report {
        bill(attempt, agent);
        attempt.inputs_opened = agent.inputs_opened.iter().map(|n| in_name(n)).collect();
        attempt.inputs_offered = agent.inputs_offered.clone();
        readings = agent.usage.clone();
    }
    let row_source = attempt.clone();
    let step_kind = state
        .step(&row_source.step)
        .map(|s| s.name.as_str().to_string())
        .unwrap_or_default();
    state.push_spend(SpendRow {
        attempt: row_source.id,
        ticket: row_source.ticket.clone(),
        project: row_source.project.clone(),
        step_kind,
        profile: row_source.profile,
        account: row_source.account.clone(),
        brief: row_source.brief.clone(),
        cost: row_source.cost,
        tokens_in: row_source.tokens_in,
        tokens_out: row_source.tokens_out,
        cost_known: row_source.cost_known,
        outcome: outcome.class(),
        at: now,
    });
    if let Some(t) = row_source.ticket.as_ref().and_then(|t| state.ticket_mut(t)) {
        t.cost = t.cost.plus(row_source.cost);
        t.cost_unknown += u32::from(!row_source.cost_known);
    }
    for reading in readings {
        budget::store_reading(state, reading, now, now);
    }
    state.emit(
        &format!("attempt/{id}"),
        EventKind::AttemptFinished,
        json!({ "outcome": format!("{:?}", outcome.class()) }),
        Actor::Attempt(*id),
        now,
    );
    telemetry::unopened(state, &row_source, now);
    true
}

/// A file under `/in` by its name alone, however the runtime spelled the path.
fn in_name(path: &str) -> String {
    path.strip_prefix("/in/").unwrap_or(path).to_string()
}

/// Takes the agent's own figures. When it could not say its cost, what was seen stands
/// where it is more.
fn bill(attempt: &mut Attempt, agent: &AgentReport) {
    let cost = agent.cost.max(Money::ZERO);
    if agent.cost_known {
        attempt.cost = cost;
        attempt.tokens_in = agent.tokens_in;
        attempt.tokens_out = agent.tokens_out;
    } else {
        attempt.cost = attempt.cost.max(cost);
        attempt.tokens_in = attempt.tokens_in.max(agent.tokens_in);
        attempt.tokens_out = attempt.tokens_out.max(agent.tokens_out);
    }
    attempt.cost_known = agent.cost_known;
    attempt.billed = true;
}

/// A report for an attempt that has ended changes its spend and what is known of its
/// account's use, and nothing else; only the first one does. The ceiling and the holds still
/// apply to what it adds. False when there was nothing to take.
pub(super) fn late_spend(
    state: &mut State,
    id: &AttemptId,
    agent: &AgentReport,
    now: Time,
) -> bool {
    let Some(before) = state.attempt(id).cloned() else {
        return false;
    };
    if before.billed || before.account.is_none() {
        return false;
    }
    let Some(attempt) = state.attempt_mut(id) else {
        return false;
    };
    bill(attempt, agent);
    let after = attempt.clone();
    late_usage(state, &after, agent, now);
    if let Some(row) = state.spend_mut(id) {
        row.cost = after.cost;
        row.tokens_in = after.tokens_in;
        row.tokens_out = after.tokens_out;
        row.cost_known = after.cost_known;
    }
    if let Some(t) = after.ticket.as_ref().and_then(|t| state.ticket_mut(t)) {
        t.cost = t.cost.minus(before.cost).plus(after.cost);
        if after.before_restart {
            t.cost_at_restart = t.cost_at_restart.plus(after.cost).minus(before.cost);
        }
        t.cost_unknown = t.cost_unknown.saturating_sub(u32::from(!before.cost_known))
            + u32::from(!after.cost_known);
    }
    if let Some(ticket) = &after.ticket
        && over_cost_ceiling(state, ticket)
    {
        park_over_ceiling(state, ticket, now);
    }
    true
}

/// The readings and the limit a late report carries hold the account as a timely one's do.
/// They were taken no later than the attempt ended, so they replace only what is older.
fn late_usage(state: &mut State, attempt: &Attempt, agent: &AgentReport, now: Time) {
    let AttemptState::Finished(ended) = attempt.state else {
        return;
    };
    for reading in agent.usage.clone() {
        budget::store_reading(state, reading, ended.at, now);
    }
    // A limit that has reset meanwhile holds nothing; one that names no time is as old as
    // the attempt.
    if let AgentEnd::UsageLimited { resets } = agent.end
        && let Some(account) = &attempt.account
    {
        let until = resets.unwrap_or_else(|| ended.at.plus(state.policy().timeouts.incident_wait));
        if until > now {
            budget::hold_until_reset(state, account, Some(until), now);
        }
    }
}

/// The one way an attempt ends with a decided outcome: record it, count it against the
/// ticket (only `work` counts), apply the cost ceiling, then hand over to the pipeline.
pub(crate) fn finish_attempt(
    state: &mut State,
    id: &AttemptId,
    outcome: Outcome,
    report: Option<Report>,
    now: Time,
) {
    if !record_finish(state, id, outcome, report.as_ref(), now) {
        return;
    }
    let Some(attempt) = state.attempt(id).cloned() else {
        return;
    };
    let step_id = attempt.step;
    // A refused result is handed back once, and that attempt is not counted (spec 12 section 2).
    if let Some(Report::Agent(agent)) = &report
        && agent.notes_cut
    {
        let about = match &attempt.ticket {
            Some(t) => format!("ticket/{t}"),
            None => format!("run/{}", attempt.run),
        };
        state.emit(
            &about,
            EventKind::BriefNotesCut,
            json!({ "warning": "The project notes are longer than 2 KiB. The agent was given only their start." }),
            Actor::Kernel,
            now,
        );
    }
    let refused = refusal(state, &step_id, &outcome, report.as_ref());
    // Kept on every refused attempt: the history and a replacement step are told its own.
    if let (Some(reasons), Some(attempt)) = (&refused, state.attempt_mut(id)) {
        attempt.refused = reasons.clone();
    }
    let hand_back = refused.filter(|_| {
        state
            .step(&step_id)
            .is_some_and(|s| s.handed_back.is_empty())
    });
    if let (Some(ticket), None) = (&attempt.ticket, &hand_back) {
        state.count_outcome(ticket, &outcome);
    }
    if let Some(step) = state.step_mut(&step_id)
        && (step.state == StepState::Leased || step.state == StepState::Running)
    {
        step.state = StepState::Ready;
    }
    if let Some(ticket) = &attempt.ticket
        && over_cost_ceiling(state, ticket)
    {
        park_over_ceiling(state, ticket, now);
        return;
    }
    if let Some(reasons) = hand_back {
        if let Some(a) = state.attempt_mut(id) {
            a.handed_back = true;
        }
        if let Some(step) = state.step_mut(&step_id) {
            step.handed_back = reasons;
        }
        return;
    }
    pipeline::advance(state, &step_id, &outcome, &Facts::of(*id, report), now);
}

/// The reasons a finished agent run was refused; `None` when it was not.
fn refusal(
    state: &State,
    step_id: &StepId,
    outcome: &Outcome,
    report: Option<&Report>,
) -> Option<Vec<String>> {
    let (Outcome::Work(WorkDetail::NoResult), Some(Report::Agent(agent))) = (outcome, report)
    else {
        return None;
    };
    let step = state.step(step_id)?;
    if agent.end != AgentEnd::Finished {
        return None;
    }
    let reasons = super::reports::refusal_reasons(state, step, agent);
    (!reasons.is_empty()).then_some(reasons)
}

fn park_over_ceiling(state: &mut State, ticket: &TicketId, now: Time) {
    // Parking ends the live attempts, which are then charged what was seen of them.
    super::park_ticket(
        state,
        ticket,
        "the ticket reached its cost ceiling",
        Vec::new(),
        now,
    );
    let spent = state.ticket(ticket).map(|t| format!("spent {}", t.spent()));
    if let Some(park) = state.ticket_mut(ticket).and_then(|t| t.park.as_mut()) {
        park.tried.extend(spent);
    }
}

/// What the ticket has spent since its last restart, the running attempts included.
fn spent_so_far(state: &State, ticket: &Ticket) -> Money {
    let running = state
        .attempts()
        .values()
        .filter(|a| a.ticket.as_ref() == Some(&ticket.id))
        .fold(Money::ZERO, |sum, a| sum.plus(a.seen().cost));
    ticket.cost.minus(ticket.cost_at_restart).plus(running)
}

/// What an attempt may still spend: what is left of its ticket's ceiling.
pub(super) fn cost_cap(state: &State, ticket: Option<&TicketId>, profile: Profile) -> Money {
    let Some(t) = ticket.and_then(|t| state.ticket(t)) else {
        return state.policy().ceiling(profile);
    };
    let ceiling = state.policy().ceiling(t.plan_profile.unwrap_or(t.profile));
    ceiling.minus(spent_so_far(state, t)).max(Money::ZERO)
}

fn over_cost_ceiling(state: &State, ticket: &TicketId) -> bool {
    let Some(t) = state.ticket(ticket) else {
        return false;
    };
    let active = matches!(t.kind, TicketKind::Change | TicketKind::Task { .. })
        && t.state == TicketState::Active;
    active
        && crate::escalation::over_ceiling(
            spent_so_far(state, t),
            t.plan_profile.unwrap_or(t.profile),
            state.policy(),
        )
}

/// Tells the runner to stop an attempt and removes it from the books at once, so a
/// cancelled or parked ticket holds no container the kernel knows of (invariant 9). The
/// kernel's decision is not the attempt's fault: it ends `blocked/needs_human`.
pub(crate) fn abort_attempt(state: &mut State, id: &AttemptId, now: Time) {
    if let Some(a) = state.attempt_mut(id) {
        a.cancel = true;
    }
    if record_finish(
        state,
        id,
        Outcome::Blocked(BlockedDetail::NeedsHuman),
        None,
        now,
    ) {
        state.emit(
            &format!("attempt/{id}"),
            EventKind::AttemptCancelRequested,
            json!({}),
            Actor::Kernel,
            now,
        );
    }
}

/// True for steps the kernel runs itself, which never reach a runner.
pub(crate) fn is_kernel_side(executor: Executor) -> bool {
    match executor {
        Executor::Approval | Executor::Publish => true,
        Executor::Agent(_)
        | Executor::Command
        | Executor::Gates
        | Executor::Review
        | Executor::Merge
        | Executor::Probe => false,
    }
}
