//! Runners, leases and attempts: register, claim, heartbeat, and the one way an attempt
//! ends (spec 03 section 6; spec 04 section 3).

use super::{Handled, budget, refuse, scheduling, work};
use crate::command::{AgentEnd, Assignment, NewRunner, RefusalCode, Reply, Report};
use crate::model::account::SpendRow;
use crate::model::attempt::{Attempt, BlockedDetail, Markers, NewAttempt, Outcome, WorkDetail};
use crate::model::event::{Actor, EventKind};
use crate::model::infra::{IncidentKind, Runner};
use crate::model::run::{Executor, StepState};
use crate::model::ticket::{TicketKind, TicketState};
use crate::pipeline::{self, Facts};
use crate::state::State;
use crate::time::{Money, Time};
use crate::types::{AttemptId, RunnerId, StepId, TicketId};
use serde_json::json;

/// The version of the brief templates assignments carry, for the spend ledger.
const BRIEF_VERSION: u32 = 1;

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
            Ok(assignment) => assignments.push(assignment),
            // A step that cannot be built into work would head the queue for ever: it ends
            // here, with an incident, and the claim goes on to the next one (L3).
            Err(refusal) => fail_unbuildable(state, &step, &refusal.message, now),
        }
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
        brief_version: BRIEF_VERSION,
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
    let mut stop = Vec::new();
    for id in running {
        let wanted = state
            .attempt(id)
            .is_some_and(|a| &a.runner == runner && a.is_live() && !a.cancel);
        if !wanted {
            stop.push(*id);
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
    Ok(Reply::Cancellations(stop))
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
    if attempt.finish(now, outcome).is_err() {
        return false;
    }
    let mut readings = Vec::new();
    if let Some(Report::Agent(agent)) = report {
        attempt.cost = agent.cost;
        attempt.tokens_in = agent.tokens_in;
        attempt.tokens_out = agent.tokens_out;
        attempt.inputs_opened = agent.inputs_opened.clone();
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
        brief_version: row_source.brief_version,
        cost: row_source.cost,
        tokens_in: row_source.tokens_in,
        tokens_out: row_source.tokens_out,
        outcome: outcome.class(),
        at: now,
    });
    if let Some(t) = row_source.ticket.as_ref().and_then(|t| state.ticket_mut(t)) {
        t.cost = t.cost.plus(row_source.cost);
    }
    for reading in readings {
        budget::store_reading(state, reading, now);
    }
    state.emit(
        &format!("attempt/{id}"),
        EventKind::AttemptFinished,
        json!({ "outcome": format!("{:?}", outcome.class()) }),
        Actor::Attempt(*id),
        now,
    );
    true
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
    let hand_back = refused_first_time(state, &step_id, &outcome, report.as_ref());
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
        super::park_ticket(
            state,
            ticket,
            "the ticket reached its cost ceiling",
            vec![format!(
                "spent {}",
                state.ticket(ticket).map(|t| t.cost).unwrap_or(Money::ZERO)
            )],
            now,
        );
        return;
    }
    if let Some(reasons) = hand_back {
        if let Some(step) = state.step_mut(&step_id) {
            step.handed_back = reasons;
        }
        return;
    }
    pipeline::advance(state, &step_id, &outcome, &Facts::of(*id, report), now);
}

/// The reasons a finished agent run was refused, when this is the first refusal of its step.
fn refused_first_time(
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
    if agent.end != AgentEnd::Finished || !step.handed_back.is_empty() {
        return None;
    }
    let reasons = super::reports::refusal_reasons(state, step, agent);
    (!reasons.is_empty()).then_some(reasons)
}

fn over_cost_ceiling(state: &State, ticket: &TicketId) -> bool {
    let Some(t) = state.ticket(ticket) else {
        return false;
    };
    let active = matches!(t.kind, TicketKind::Change | TicketKind::Task { .. })
        && t.state == TicketState::Active;
    active
        && crate::escalation::over_ceiling(
            t.cost.minus(t.cost_at_restart),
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
        | Executor::Merge => false,
    }
}
