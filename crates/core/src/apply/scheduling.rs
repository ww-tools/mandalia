//! Scheduling (spec 04 section 8): the ready set, its order, the filters that hold an item
//! back with a recorded reason and an end, assignment by labels and free capacity, and
//! the stall invariant. `plan` reads the state and changes nothing, so a claim and the
//! tick's schedule phase always agree.

use super::attempts::is_kernel_side;
use crate::model::attempt::Attempt;
const STALL: &str = "stall";
use super::budget;
use crate::model::event::{Actor, EventKind};
use crate::model::infra::{IncidentKind, Runner};
use crate::model::run::{Step, StepState};
use crate::model::ticket::{Ticket, TicketKind};
use crate::state::{Hold, HoldReason, State};
use crate::time::Time;
use crate::types::{Priority, RunnerId, StepId};
use serde_json::json;

/// One ready item and why it is held back, if it is.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub step: StepId,
    pub hold: Option<Hold>,
}

fn is_agent_step(step: &Step) -> bool {
    step.agent_role().is_some()
}

fn ticket_of<'a>(state: &'a State, step: &Step) -> Option<&'a Ticket> {
    state
        .run(&step.run)
        .and_then(|r| r.ticket.as_ref())
        .and_then(|t| state.ticket(t))
}

/// How many tickets this one unblocks: open tickets that depend on it.
fn unblocks(state: &State, ticket: Option<&Ticket>) -> usize {
    let Some(ticket) = ticket else {
        return 0;
    };
    state
        .tickets()
        .values()
        .filter(|t| !t.state.is_closed() && t.deps.contains(&ticket.id))
        .count()
}

fn connected(state: &State, runner: &Runner, now: Time) -> bool {
    now.since(runner.last_seen) <= state.policy().timeouts.lease_ttl
}

fn live_deadline(attempt: &Attempt, fallback: Time) -> Time {
    attempt.hard_deadline().unwrap_or(fallback)
}

/// The earliest hard deadline among live attempts that match `which`: the bound of a hold
/// that waits for running work to end.
fn earliest_end(state: &State, now: Time, which: impl Fn(&Attempt) -> bool) -> Option<Time> {
    state
        .attempts()
        .values()
        .filter(|a| a.is_live() && which(a))
        .map(|a| live_deadline(a, now))
        .min()
}

/// The ready set in dispatch order, each with its hold if one applies.
pub(crate) fn plan(state: &State, now: Time) -> Vec<Item> {
    let mut ready: Vec<&Step> = state
        .steps()
        .values()
        .filter(|s| s.state == StepState::Ready && !is_kernel_side(s.executor()))
        .filter(|s| state.run(&s.run).is_some_and(|r| !r.state.is_terminal()))
        .filter(|s| {
            ticket_of(state, s).is_none_or(|t| {
                t.state == crate::model::ticket::TicketState::Active && !state.is_blocked(t)
            })
        })
        .collect();
    ready.sort_by_cached_key(|s| order_key(state, s));
    ready
        .into_iter()
        .map(|s| Item {
            step: s.id,
            hold: hold_for(state, s, now),
        })
        .collect()
}

/// Priority, then environment repairs first among peers, then how many tickets it
/// unblocks (more first), then age.
fn order_key(
    state: &State,
    step: &Step,
) -> (Priority, bool, std::cmp::Reverse<usize>, Time, StepId) {
    let ticket = ticket_of(state, step);
    (
        ticket.map_or(Priority::P2, |t| t.priority),
        !ticket.is_some_and(|t| t.repair),
        std::cmp::Reverse(unblocks(state, ticket)),
        ticket.map_or_else(
            || state.run(&step.run).map_or(Time::EPOCH, |r| r.created),
            |t| t.created,
        ),
        step.id,
    )
}

/// A matching connected runner has the labels; one with room for the step's weight is free.
fn runners_for<'a>(state: &'a State, step: &Step, now: Time) -> Vec<&'a Runner> {
    state
        .runners()
        .values()
        .filter(|r| connected(state, r, now) && r.has_labels(&step.labels))
        .collect()
}

fn has_room(state: &State, runner: &Runner, step: &Step) -> bool {
    runner
        .capacity
        .saturating_sub(state.runner_load(&runner.id))
        >= step.weight
}

/// True when some connected runner could take the step now.
pub(crate) fn capacity_exists(state: &State, step: &Step, now: Time) -> bool {
    runners_for(state, step, now)
        .into_iter()
        .any(|r| has_room(state, r, step))
}

fn hold_for(state: &State, step: &Step, now: Time) -> Option<Hold> {
    let hold = |reason, until| Some(Hold { reason, until });
    if state
        .holds()
        .get(&step.id)
        .is_some_and(|h| h.reason == HoldReason::Injected)
    {
        return hold(HoldReason::Injected, None);
    }
    if let Some(at) = step.not_before.filter(|at| *at > now) {
        return hold(HoldReason::NotBefore, Some(at));
    }
    let ticket = ticket_of(state, step);
    let project = state.run(&step.run).map(|r| r.project.clone());
    if is_agent_step(step)
        && let Some(found) = agent_hold(state, step, ticket, project.as_ref(), now)
    {
        return Some(found);
    }
    if let (Some(t), Some(p)) = (ticket, project.as_ref().and_then(|p| state.project(p))) {
        let fix_ticket = p.base_broken.as_ref();
        if matches!(t.kind, TicketKind::Change) && fix_ticket.is_some_and(|fix| fix != &t.id) {
            return hold(
                HoldReason::BaseBroken,
                Some(now.plus(state.policy().timeouts.incident_wait)),
            );
        }
    }
    let runners = runners_for(state, step, now);
    if runners.is_empty() {
        return hold(
            HoldReason::NoRunner,
            Some(now.plus(state.policy().timeouts.lease_ttl)),
        );
    }
    if !runners.iter().any(|r| has_room(state, r, step)) {
        let ids: Vec<&RunnerId> = runners.iter().map(|r| &r.id).collect();
        let until = earliest_end(state, now, |a| ids.contains(&&a.runner))
            .unwrap_or(now.plus(state.policy().timeouts.lease_ttl));
        return hold(HoldReason::NoCapacity, Some(until));
    }
    if !step.skipped_once
        && let (Some(t), Some(project)) = (ticket, project.as_ref())
        && let Some(until) = path_overlap(state, t, project, now)
    {
        return hold(HoldReason::PathOverlap, Some(until));
    }
    None
}

/// The filters that apply to agent steps only: pause, the account's budget, the self-work
/// share, and the parallel limits.
fn agent_hold(
    state: &State,
    step: &Step,
    ticket: Option<&Ticket>,
    project: Option<&crate::types::ProjectId>,
    now: Time,
) -> Option<Hold> {
    let hold = |reason, until| Some(Hold { reason, until });
    if state.is_paused() {
        return hold(HoldReason::Paused, None);
    }
    let role = step.agent_role()?;
    let account = &state.policy().settings_for(role, step.profile).account;
    if let Some(usage) = state.account(account).map(|a| &a.usage)
        && usage.is_held(now)
    {
        let until = usage
            .hold_until
            .filter(|t| *t > now)
            .or_else(|| {
                state
                    .wait_for(&crate::model::wait::WaitSubject::Account(account.clone()))
                    .map(|w| w.deadline())
            })
            .or(Some(now.plus(state.policy().timeouts.incident_wait)));
        return hold(HoldReason::Budget(account.clone()), until);
    }
    let kernel = project
        .and_then(|p| state.project(p))
        .is_some_and(|p| p.kernel_project);
    let p0 = ticket.is_some_and(|t| t.priority == Priority::P0);
    if kernel
        && !p0
        && let Some(until) = budget::self_work_hold(state, now)
    {
        return hold(HoldReason::SelfWorkShare, Some(until));
    }
    let running = |a: &Attempt| state.step(&a.step).is_some_and(is_agent_step);
    let total = state
        .attempts()
        .values()
        .filter(|a| a.is_live() && running(a))
        .count();
    if total >= state.policy().limits.max_parallel as usize {
        return hold(HoldReason::GlobalLimit, earliest_end(state, now, running));
    }
    let in_project = state
        .attempts()
        .values()
        .filter(|a| a.is_live() && running(a) && Some(&a.project) == project)
        .count();
    if in_project >= state.policy().limits.per_project as usize {
        return hold(
            HoldReason::ProjectLimit,
            earliest_end(state, now, |a| running(a) && Some(&a.project) == project),
        );
    }
    None
}

fn hints_overlap(a: &[String], b: &[String]) -> bool {
    a.iter().any(|x| {
        b.iter()
            .any(|y| x == y || x.starts_with(y.as_str()) || y.starts_with(x.as_str()))
    })
}

/// When running work in the same project touches paths this ticket's hints name: the end of
/// that work. A soft preference, held once.
fn path_overlap(
    state: &State,
    ticket: &Ticket,
    project: &crate::types::ProjectId,
    now: Time,
) -> Option<Time> {
    if ticket.path_hints.is_empty() {
        return None;
    }
    state
        .attempts()
        .values()
        .filter(|a| a.is_live() && &a.project == project && a.ticket.as_ref() != Some(&ticket.id))
        .filter(|a| {
            a.ticket
                .as_ref()
                .and_then(|t| state.ticket(t))
                .is_some_and(|t| hints_overlap(&t.path_hints, &ticket.path_hints))
        })
        .map(|a| live_deadline(a, now))
        .min()
}

/// The next step for this runner to lease, in order, or none. A step held only for its path
/// hints is passed over once and marked, so the next look lets it through.
pub(crate) fn next_for(state: &mut State, runner_id: &RunnerId, now: Time) -> Option<StepId> {
    let runner = state.runner(runner_id)?.clone();
    let items = plan(state, now);
    let mut skipped = Vec::new();
    let mut chosen = None;
    for item in items {
        let Some(step) = state.step(&item.step) else {
            continue;
        };
        match &item.hold {
            None if runner.has_labels(&step.labels) && has_room(state, &runner, step) => {
                chosen = Some(item.step);
                break;
            }
            Some(h) if h.reason == HoldReason::PathOverlap => skipped.push(item.step),
            Some(_) | None => {}
        }
    }
    mark_skipped(state, &skipped);
    chosen
}

fn mark_skipped(state: &mut State, steps: &[StepId]) {
    for id in steps {
        if let Some(step) = state.step_mut(id) {
            step.skipped_once = true;
        }
    }
}

/// The room of the biggest registered runner that has the labels a step asks for, when every
/// such runner is smaller than the step's weight: no runner can ever take it, however idle.
/// `None` when the step fits some runner, or when no runner has its labels at all (that is
/// `NoRunner`, a different problem).
fn too_heavy_for_all(state: &State, step: &Step) -> Option<u32> {
    let biggest = state
        .runners()
        .values()
        .filter(|r| r.has_labels(&step.labels))
        .map(|r| r.capacity)
        .max()?;
    (biggest < step.weight).then_some(biggest)
}

/// One problem per step that no runner can ever take, in plain words, instead of a hold that
/// rolls on for ever with nobody told.
fn report_oversized(state: &mut State, steps: &[(StepId, u32)], now: Time) {
    for (id, biggest) in steps {
        let fingerprint = format!("too-heavy:{id}");
        if state
            .incidents()
            .values()
            .any(|i| i.fingerprint == fingerprint && i.is_open())
        {
            continue;
        }
        let Some(step) = state.step(id) else {
            continue;
        };
        let weight = step.weight;
        let ticket = ticket_of(state, step).map(|t| t.id.clone());
        let what = ticket
            .as_ref()
            .map_or_else(|| format!("The step {id}"), |t| format!("The work for {t}"));
        let mut subjects = vec![format!("step/{id}")];
        subjects.extend(ticket.map(|t| format!("ticket/{t}")));
        state.open_incident(
            IncidentKind::Environment,
            &fingerprint,
            &format!(
                "{what} needs room for {weight} at once, but the biggest worker that can do it has room for {biggest}. It will wait until a bigger worker is added or one is made bigger."
            ),
            subjects,
            now,
        );
    }
}

/// The tick's schedule phase: record a hold for every held item, and check the stall
/// invariant (L3): ready work, capacity, no valid hold, nothing dispatched for
/// `stall_ticks` consecutive ticks is one `stall` incident naming the items.
pub(crate) fn record_holds(state: &mut State, now: Time) {
    let items = plan(state, now);
    let mut holds = std::collections::BTreeMap::new();
    let mut skipped = Vec::new();
    let mut stalled = Vec::new();
    let mut oversized = Vec::new();
    for item in &items {
        let Some(step) = state.step(&item.step) else {
            continue;
        };
        let unbounded = item.hold.as_ref().is_none_or(|h| !h.is_bounded(now));
        if unbounded && capacity_exists(state, step, now) {
            stalled.push(item.step);
        }
        if let Some(biggest) = too_heavy_for_all(state, step) {
            oversized.push((item.step, biggest));
        }
        if let Some(hold) = &item.hold {
            if hold.reason == HoldReason::PathOverlap {
                skipped.push(item.step);
            }
            holds.insert(item.step, hold.clone());
        }
    }
    mark_skipped(state, &skipped);
    state.meta_mut().holds = holds;
    report_oversized(state, &oversized, now);
    let streak = if stalled.is_empty() {
        0
    } else {
        state.meta().stall_streak.saturating_add(1)
    };
    state.meta_mut().stall_streak = streak;
    if streak >= state.policy().stall_ticks {
        let subjects: Vec<String> = stalled
            .iter()
            .flat_map(|id| {
                let ticket = state
                    .step(id)
                    .and_then(|s| ticket_of(state, s))
                    .map(|t| format!("ticket/{}", t.id));
                std::iter::once(format!("step/{id}")).chain(ticket)
            })
            .collect();
        state.open_incident(
            IncidentKind::Stall,
            STALL,
            &format!("{} ready item(s) stayed undispatched for {streak} ticks with capacity free and no valid hold", stalled.len()),
            subjects,
            now,
        );
        state.emit(
            "engine",
            EventKind::TickStalled,
            json!({ "items": stalled.len() }),
            Actor::Kernel,
            now,
        );
        state.meta_mut().stall_streak = 0;
    }
}
