//! The reconcile tick as separate phases (spec 04 section 13): expire, advance, schedule,
//! services and schedules, garbage, invariants. Each is a public function so the engine
//! can put each behind its own failure boundary (L4); `Command::Tick` runs them in order.

use super::attempts::{finish_attempt, is_kernel_side};
use super::tickets::{answer_with, park_ticket};
use super::{Handled, budget, runs, schedules, scheduling, services};
use crate::command::Reply;
use crate::model::attempt::{EnvDetail, Outcome, WorkDetail};
use crate::model::event::{Actor, EventKind};
use crate::model::infra::IncidentKind;
use crate::model::run::{RunState, StepSpec, StepState};
use crate::model::ticket::TicketKind;
use crate::model::wait::{OnTimeout, Wait, WaitSubject};
use crate::pipeline;
use crate::state::State;
use crate::time::Time;
use crate::types::{AttemptId, StepId, TicketId};
use serde_json::json;

pub(super) fn tick(state: &mut State, now: Time) -> Handled {
    begin_tick(state, now);
    expire(state, now);
    advance_phase(state, now);
    schedule(state, now);
    services_and_schedules(state, now);
    garbage(state, now);
    invariants_phase(state, now);
    Ok(Reply::Done)
}

/// Counts the tick. The engine calls this once, then each phase.
pub fn begin_tick(state: &mut State, now: Time) {
    state.set_clock(now);
    let meta = state.meta_mut();
    meta.tick = meta.tick.saturating_add(1);
}

/// Phase 2: leases, timeouts and waits past their deadline, and usage holds that reset.
pub fn expire(state: &mut State, now: Time) {
    expire_attempts(state, now);
    let due: Vec<Wait> = state
        .waits()
        .values()
        .filter(|w| w.is_due(now))
        .cloned()
        .collect();
    for wait in due {
        expire_wait(state, &wait, now);
    }
    budget::release_due_holds(state, now);
}

/// What ended an attempt that ran out of time.
enum Expiry {
    LeaseMissed,
    NoProgress,
    HardTimeout,
}

fn expire_attempts(state: &mut State, now: Time) {
    let mut ended: Vec<(AttemptId, Expiry)> = Vec::new();
    for a in state.attempts().values().filter(|a| a.is_live()) {
        if a.lease_expires().is_some_and(|t| t <= now) {
            ended.push((a.id, Expiry::LeaseMissed));
        } else if a.no_progress_deadline().is_some_and(|t| t <= now) {
            ended.push((a.id, Expiry::NoProgress));
        } else if a.hard_deadline().is_some_and(|t| t <= now) {
            ended.push((a.id, Expiry::HardTimeout));
        }
    }
    for (id, why) in ended {
        let agent_step = state
            .attempt(&id)
            .and_then(|a| state.step(&a.step))
            .is_some_and(|s| s.agent_role().is_some());
        let outcome = match why {
            Expiry::LeaseMissed => Outcome::Environment(EnvDetail::RunnerLost),
            Expiry::NoProgress => Outcome::Environment(EnvDetail::TimeoutInfra),
            // The agent used all its time and still made progress: it produced no result.
            Expiry::HardTimeout if agent_step => Outcome::Work(WorkDetail::NoResult),
            Expiry::HardTimeout => Outcome::Environment(EnvDetail::TimeoutInfra),
        };
        if matches!(why, Expiry::NoProgress | Expiry::HardTimeout) {
            // The runner is asked to stop it at its next heartbeat (R1).
            if let Some(a) = state.attempt_mut(&id) {
                a.cancel = true;
            }
        }
        finish_attempt(state, &id, outcome, None, now);
    }
}

/// A wait reached its deadline: its `on_timeout` happens, and the wait is gone.
fn expire_wait(state: &mut State, wait: &Wait, now: Time) {
    state.remove_wait(&wait.id());
    state.emit(
        "engine",
        EventKind::WaitExpired,
        json!({ "reason": wait.reason() }),
        Actor::Kernel,
        now,
    );
    match (wait.subject(), wait.on_timeout()) {
        (WaitSubject::Step(step), OnTimeout::Fail) => fail_step(state, step, now),
        (WaitSubject::Step(step), _) => {
            if let Some(s) = state.step_mut(step) {
                s.not_before = None;
            }
        }
        (WaitSubject::Question(question), OnTimeout::ApplyDefault) => {
            apply_default_answer(state, question, now)
        }
        (WaitSubject::Question(question), _) => park_waiting(state, question, now),
        (WaitSubject::Ticket(parent), _) if crate::pipeline::still_split(state, parent) => {
            let deadline = now.plus(state.policy().timeouts.question_wait);
            let subject = WaitSubject::Ticket(parent.clone());
            state.add_wait(subject, wait.reason(), deadline, OnTimeout::Park);
        }
        (WaitSubject::Ticket(ticket), _) => {
            park_ticket(state, ticket, wait.reason(), Vec::new(), now);
        }
        (WaitSubject::Approval(step), _) => {
            let default = match state.step(step).map(|s| &s.spec) {
                Some(StepSpec::Approval {
                    default_approved, ..
                }) => *default_approved,
                Some(_) | None => false,
            };
            runs::resolve_approval(state, step, default, now);
        }
        (WaitSubject::Credential(subject), _) => {
            // Still no passing probe: keep it held and look again later.
            let deadline = now.plus(state.policy().timeouts.incident_wait);
            state.add_wait(
                WaitSubject::Credential(subject.clone()),
                wait.reason(),
                deadline,
                OnTimeout::Reprobe,
            );
        }
        (WaitSubject::Account(_) | WaitSubject::Project(_), _) => {}
    }
}

fn fail_step(state: &mut State, step: &StepId, now: Time) {
    let Some(s) = state.step_mut(step) else {
        return;
    };
    s.state = StepState::Failed;
    let run = s.run;
    let ticket = state.run_ticket(&run);
    runs::settle_run(state, &run, now);
    if let Some(ticket) = ticket {
        park_ticket(state, &ticket, "a step waited too long", Vec::new(), now);
    }
}

/// A reversible question's deadline passed: its recommended default applies.
fn apply_default_answer(state: &mut State, question: &TicketId, now: Time) {
    let Some(TicketKind::Question(q)) = state.ticket(question).map(|t| t.kind.clone()) else {
        return;
    };
    if state.ticket(question).is_some_and(|t| t.state.is_closed()) {
        return;
    }
    if q.reversible {
        answer_with(
            state,
            question,
            q.recommended,
            "the recommended option applied at the deadline",
            true,
            now,
        );
    } else {
        park_waiting(state, question, now);
    }
}

/// Nobody answered in time: every ticket that waits for the question parks, not only the
/// first that asked it, since the one wait was theirs together.
fn park_waiting(state: &mut State, question: &TicketId, now: Time) {
    let waiting: Vec<TicketId> = state
        .tickets()
        .values()
        .filter(|t| !t.state.is_closed() && t.deps.contains(question))
        .map(|t| t.id.clone())
        .collect();
    for ticket in waiting {
        let why = format!("nobody answered {question} in time");
        park_ticket(state, &ticket, &why, Vec::new(), now);
    }
}

/// Phase 3: tickets that can start get a run, runs whose question was answered go on, and
/// the kernel's own steps (approval, publish) are done.
pub fn advance_phase(state: &mut State, now: Time) {
    pipeline::tick(state, now);
    let startable: Vec<TicketId> = state
        .tickets()
        .values()
        .filter(|t| state.is_ready(t))
        .map(|t| t.id.clone())
        .collect();
    for ticket in startable {
        runs::start_ticket_run(state, &ticket, now);
    }
    let waiting: Vec<_> = state
        .runs()
        .values()
        .filter(|r| r.state == RunState::Waiting)
        .filter(|r| {
            r.ticket
                .as_ref()
                .and_then(|t| state.ticket(t))
                .is_none_or(|t| !state.is_blocked(t))
        })
        .map(|r| r.id)
        .collect();
    for run in waiting {
        if let Some(r) = state.run_mut(&run) {
            r.state = RunState::Running;
        }
    }
    let kernel_steps: Vec<StepId> = state
        .steps()
        .values()
        .filter(|s| s.state == StepState::Ready && is_kernel_side(s.executor()))
        .filter(|s| {
            state
                .run(&s.run)
                .is_some_and(|r| r.state == RunState::Running)
        })
        .map(|s| s.id)
        .collect();
    for id in kernel_steps {
        run_kernel_step(state, &id, now);
    }
}

fn run_kernel_step(state: &mut State, id: &StepId, now: Time) {
    let Some(step) = state.step(id).cloned() else {
        return;
    };
    match &step.spec {
        StepSpec::Publish { .. } => pipeline::publish(state, id, now),
        StepSpec::Approval {
            default_approved: _,
            within,
        } => {
            if let Some(s) = state.step_mut(id) {
                s.state = StepState::Running;
            }
            state.add_wait(
                WaitSubject::Approval(*id),
                "waiting for a person to approve",
                now.plus(*within),
                OnTimeout::ApplyDefault,
            );
        }
        StepSpec::Agent { .. }
        | StepSpec::Command { .. }
        | StepSpec::Gates { .. }
        | StepSpec::Review
        | StepSpec::Merge
        | StepSpec::Probe { .. } => {}
    }
}

/// Phase 4: order the ready set, record each hold with its end, and check the stall invariant.
pub fn schedule(state: &mut State, now: Time) {
    scheduling::record_holds(state, now);
}

/// Phase 5: schedules fire and services are brought to their desired state.
pub fn services_and_schedules(state: &mut State, now: Time) {
    schedules::fire_due(state, now);
    services::reconcile(state, now);
}

/// Phase 7: workspaces nobody wants are removed after the grace period.
pub fn garbage(state: &mut State, now: Time) {
    super::garbage::collect(state, now);
}

/// Phase 8: every invariant that is a property of one state; a violation is one incident.
pub fn invariants_phase(state: &mut State, now: Time) {
    for violation in crate::invariants::check(state) {
        state.open_incident(
            IncidentKind::Invariant,
            &format!("invariant:{}:{}", violation.invariant, violation.subject),
            &format!(
                "invariant {} broke: {}",
                violation.invariant, violation.message
            ),
            vec![violation.subject.clone()],
            now,
        );
    }
}

/// Test hook: a ready ticket's first step is held with no reason that ends, which the stall
/// invariant must find.
#[cfg(any(test, feature = "test-hooks"))]
pub(super) fn inject_stuck_hold(state: &mut State, ticket: &TicketId, now: Time) -> Handled {
    use super::refuse;
    use crate::command::RefusalCode;
    use crate::state::{Hold, HoldReason};
    let Some(t) = state.ticket(ticket) else {
        return refuse(RefusalCode::UnknownTicket, format!("no ticket {ticket}"));
    };
    let run = match t.run {
        Some(run) => Some(run),
        None => runs::start_ticket_run(state, ticket, now),
    };
    let step = run.and_then(|r| state.run(&r)).and_then(|r| {
        r.steps
            .iter()
            .find(|s| state.step(s).is_some_and(|s| s.state == StepState::Ready))
            .copied()
    });
    let Some(step) = step else {
        return refuse(
            RefusalCode::WrongState,
            format!("{ticket} has no ready step"),
        );
    };
    state.meta_mut().holds.insert(
        step,
        Hold {
            reason: HoldReason::Injected,
            until: None,
        },
    );
    Ok(Reply::Done)
}
