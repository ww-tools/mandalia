//! The merge queue (spec 04 section 6, L21): one queue per project, serial. The head of the
//! queue is the one change whose candidate (the change on top of current main) is being
//! built and checked; a passing candidate becomes a `ForgeMerge` effect that moves `main`
//! from the commit the candidate was built on, and only a `MergePermit` can make that effect.
//! If the forge says the base moved, the candidate is rebuilt, up to a bound.
//!
//! Modelled, for the merge queue, in `models/merge_queue.rs` (ADR 0004).

use super::{Facts, append, close_done, current_profile, fail_step, succeed_step};
use crate::apply::attempts::abort_attempt;
use crate::apply::retry;
use crate::apply::scheduling::held_by_broken_base;
use crate::command::{MergeReport, Report};
use crate::model::attempt::EnvDetail;
use crate::model::effect::{EffectKind, EffectResult, MergeRequest, StatusState};
use crate::model::event::{Actor, EventKind};
use crate::model::gate::{Candidate, MergePermit, Verdict};
use crate::model::infra::IncidentKind;
use crate::model::run::{Step, StepSpec, StepState};
use crate::model::ticket::TicketState;
use crate::model::wait::{OnTimeout, WaitSubject};
use crate::state::State;
use crate::time::Time;
use crate::types::{CommitSha, GateStage, ProjectId, RunId, StepId, TicketId};
use serde_json::json;

fn project_of(state: &State, ticket: &TicketId) -> Option<ProjectId> {
    state.ticket(ticket).map(|t| t.project.clone())
}

/// A reviewed, verified change joins the queue of its project.
pub(crate) fn enqueue(state: &mut State, ticket: &TicketId, now: Time) {
    let Some(project) = project_of(state, ticket) else {
        return;
    };
    let Some(p) = state.project_mut(&project) else {
        return;
    };
    if !p.merge_queue.contains(ticket) {
        push(state, &project, ticket);
        state.emit(
            &format!("ticket/{ticket}"),
            EventKind::MergeQueued,
            json!({ "project": project.to_string() }),
            Actor::Kernel,
            now,
        );
    }
    pump(state, &project, now);
}

/// A repair goes to the front, behind the repairs already there; the rest keep their order.
fn push(state: &mut State, project: &ProjectId, ticket: &TicketId) {
    let repair = |state: &State, t: &TicketId| state.ticket(t).is_some_and(|t| t.repair);
    let at = state.project(project).map_or(0, |p| {
        if repair(state, ticket) {
            p.merge_queue
                .iter()
                .take_while(|t| repair(state, t))
                .count()
        } else {
            p.merge_queue.len()
        }
    });
    if let Some(p) = state.project_mut(project) {
        p.merge_queue.insert(at, ticket.clone());
        if at == 0 {
            p.merge_rounds = 0;
        }
    }
}

/// The ticket leaves its queue (merged, failed, conflicted, parked, cancelled): the next
/// one gets its turn, and the rounds start again.
pub(crate) fn leave(state: &mut State, ticket: &TicketId, now: Time) {
    let Some(project) = project_of(state, ticket) else {
        return;
    };
    let Some(p) = state.project_mut(&project) else {
        return;
    };
    let was_head = p.merge_queue.first() == Some(ticket);
    p.merge_queue.retain(|t| t != ticket);
    if was_head {
        p.merge_rounds = 0;
    }
    pump(state, &project, now);
}

/// Every queue has a candidate being built for its head. Safe to repeat: it only acts when
/// the head has nothing in flight.
pub(crate) fn pump_all(state: &mut State, now: Time) {
    let projects: Vec<ProjectId> = state.projects().keys().cloned().collect();
    for project in projects {
        pump(state, &project, now);
    }
}

fn merge_step(state: &State, ticket: &TicketId) -> Option<StepId> {
    let run = state.ticket(ticket)?.run?;
    state.run(&run)?.steps.iter().copied().find(|s| {
        state
            .step(s)
            .is_some_and(|s| matches!(s.spec, StepSpec::Merge) && !s.state.is_terminal())
    })
}

/// A merge effect of this project that the forge has not answered.
fn merging(state: &State, project: &ProjectId) -> bool {
    state.effects().values().any(|e| match &e.kind {
        EffectKind::ForgeMerge(request) => {
            request.project() == project
                && !matches!(e.state, crate::model::effect::EffectState::Applied)
        }
        EffectKind::ForgeOpenChange { .. }
        | EffectKind::ForgeCloseChange { .. }
        | EffectKind::KeepCommit { .. }
        | EffectKind::ForgePostStatus { .. }
        | EffectKind::WorkspaceRemove { .. }
        | EffectKind::ServiceStart { .. }
        | EffectKind::ProgramInstall { .. }
        | EffectKind::ServiceStop { .. }
        | EffectKind::ModuleEvent { .. } => false,
    })
}

fn held(state: &State, project: &ProjectId, ticket: &TicketId) -> bool {
    match (state.project(project), state.ticket(ticket)) {
        (Some(p), Some(t)) => held_by_broken_base(p, t),
        _ => false,
    }
}

/// A change that is not the one to merge now keeps its place and drops its candidate: the
/// merge step, and whoever works on it, stop.
fn step_aside(state: &mut State, ticket: &TicketId, now: Time) {
    let Some(step) = merge_step(state, ticket) else {
        return;
    };
    if let Some(attempt) = state.live_attempt_of(&step).map(|a| a.id) {
        abort_attempt(state, &attempt, now);
    }
    state.clear_waits(&WaitSubject::Step(step));
    state.meta_mut().holds.remove(&step);
    if let Some(s) = state.step_mut(&step) {
        s.state = StepState::Cancelled;
    }
    if let Some(change) = state.change_mut(ticket) {
        change.candidate = None;
    }
}

fn pump(state: &mut State, project: &ProjectId, now: Time) {
    loop {
        let Some(head) = state
            .project(project)
            .and_then(|p| p.merge_queue.first().cloned())
        else {
            return;
        };
        let live = state.ticket(&head).filter(|t| {
            t.state == TicketState::Active && t.run.is_some() && state.change(&head).is_some()
        });
        let Some(run) = live.and_then(|t| t.run) else {
            // The head can no longer merge: it is gone from the queue.
            if let Some(p) = state.project_mut(project) {
                p.merge_queue.retain(|t| t != &head);
                p.merge_rounds = 0;
            }
            continue;
        };
        let turn = (!held(state, project, &head)).then_some(&head);
        let queue = state
            .project(project)
            .map(|p| p.merge_queue.clone())
            .unwrap_or_default();
        for other in queue.iter().filter(|t| Some(*t) != turn) {
            step_aside(state, other, now);
        }
        if turn.is_some() && !merging(state, project) && merge_step(state, &head).is_none() {
            let profile = current_profile(state, &head);
            append(state, &run, StepSpec::Merge, profile, Vec::new(), now);
        }
        return;
    }
}

/// True when the ticket is the one whose candidate may be built now.
fn has_turn(state: &State, project: &ProjectId, ticket: &TicketId) -> bool {
    let first = state.project(project).and_then(|p| p.merge_queue.first());
    first == Some(ticket) && !held(state, project, ticket)
}

/// An approval was given: the change joins the queue.
pub(crate) fn approved(state: &mut State, step: &Step, ticket: &TicketId, now: Time) {
    succeed_step(state, &step.id);
    enqueue(state, ticket, now);
}

/// The change does not apply on main. That is not a work failure (L22): a conflict-resolution
/// `implement` continues the branch, and then verify and review run again.
pub(crate) fn conflict(state: &mut State, step: &Step, ticket: &TicketId, now: Time) {
    fail_step(state, &step.id);
    leave(state, ticket, now);
    if let Some(change) = state.change_mut(ticket) {
        change.verified = false;
        change.candidate = None;
    }
    state.emit(
        &format!("ticket/{ticket}"),
        EventKind::MergeConflict,
        json!({}),
        Actor::Kernel,
        now,
    );
    let profile = current_profile(state, ticket);
    append(
        state,
        &step.run,
        super::agent_spec(crate::types::Role::Implement, None, true),
        profile,
        Vec::new(),
        now,
    );
}

/// The candidate was built and its gates passed (or were known): the verdict carries to the
/// candidate's tree, a permit is granted, and the merge effect is queued.
pub(crate) fn candidate_ok(
    state: &mut State,
    step: &Step,
    ticket: &TicketId,
    facts: &Facts,
    now: Time,
) {
    let Some(Report::MergeCandidate(MergeReport::Candidate {
        commit,
        tree,
        base,
        facts: seen,
    })) = &facts.report
    else {
        return;
    };
    succeed_step(state, &step.id);
    super::verify::record_results(state, &step.run, tree, Some(base), seen, facts.attempt, now);
    let Some(project) = project_of(state, ticket) else {
        return;
    };
    let main = main_of(state, &project);
    if let Some(change) = state.change_mut(ticket) {
        change.candidate = Some(Candidate {
            base: base.clone(),
            commit: commit.clone(),
            tree: tree.clone(),
        });
    }
    state.emit(
        &format!("ticket/{ticket}"),
        EventKind::MergeCandidate,
        json!({ "commit": commit.as_str() }),
        Actor::Kernel,
        now,
    );
    // Main moved while the candidate was being built: it was built on a stale base.
    if base != &main {
        rebuild(state, ticket, &project, now);
        return;
    }
    let Some(request) = request_for(state, &step.run, ticket, commit, tree, base) else {
        rebuild(state, ticket, &project, now);
        return;
    };
    state.queue_effect(EffectKind::ForgeMerge(request), now);
}

/// A permit exists only for a tree whose merge-stage gates passed and whose patch has a
/// passing verdict; the verdict is carried from the head to the candidate's tree. The gates
/// are those of the run, which built and tried the candidate: the project's setup may have
/// changed since (spec 06).
fn request_for(
    state: &mut State,
    run: &RunId,
    ticket: &TicketId,
    commit: &CommitSha,
    tree: &crate::types::TreeHash,
    base: &CommitSha,
) -> Option<MergeRequest> {
    let patch = state.change(ticket)?.patch_id.clone();
    let carried = {
        let found = state
            .verdicts()
            .iter()
            .find(|v| v.pass && &v.ticket == ticket && v.carries_to(&patch))?;
        Verdict {
            tree: tree.clone(),
            ..found.clone()
        }
    };
    state.put_verdict(carried.clone());
    let run = state.run(run)?;
    let (project, manifest) = (run.project.clone(), &run.manifest);
    let required: Vec<_> = manifest
        .stage_gates(GateStage::Merge)
        .iter()
        .map(|g| (g.id.clone(), g.config_hash(&manifest.env)))
        .collect();
    let results: Vec<_> = state.gate_results().iter().collect();
    let permit = MergePermit::grant(tree, &patch, &required, &results, &carried).ok()?;
    Some(MergeRequest::new(
        permit,
        project,
        ticket.clone(),
        commit.clone(),
        base.clone(),
    ))
}

fn main_of(state: &State, project: &ProjectId) -> CommitSha {
    state
        .project(project)
        .and_then(|p| p.main.clone())
        .unwrap_or_else(CommitSha::zero)
}

/// The base moved: another round, bounded. Past the bound the ticket leaves the queue with one
/// incident and a bounded wait, after which it parks.
fn rebuild(state: &mut State, ticket: &TicketId, project: &ProjectId, now: Time) {
    // One that a repair went ahead of, or that the broken base holds, spends no round.
    if !has_turn(state, project, ticket) {
        pump(state, project, now);
        return;
    }
    let max = state.policy().merge_rounds_max;
    let rounds = {
        let Some(p) = state.project_mut(project) else {
            return;
        };
        p.merge_rounds = p.merge_rounds.saturating_add(1);
        p.merge_rounds
    };
    state.emit(
        &format!("ticket/{ticket}"),
        EventKind::MergeBaseMoved,
        json!({ "round": rounds }),
        Actor::Kernel,
        now,
    );
    if rounds < max {
        pump(state, project, now);
        return;
    }
    leave(state, ticket, now);
    state.open_incident(
        IncidentKind::MergeRounds,
        &format!("merge-rounds:{ticket}"),
        &format!("the base of {project} moved {rounds} times while {ticket} was being merged"),
        vec![format!("ticket/{ticket}"), format!("project/{project}")],
        now,
    );
    let deadline = now.plus(state.policy().timeouts.incident_wait);
    state.add_wait(
        WaitSubject::Ticket(ticket.clone()),
        "the merge gave up after too many rounds: waiting for a person",
        deadline,
        OnTimeout::Park,
    );
}

/// The forge answered the merge effect. `Merged` moves main and finishes the ticket;
/// `BaseMoved` rebuilds; a failure is the forge's, not the work's (`environment/forge_error`).
pub(crate) fn effect_result(
    state: &mut State,
    request: &MergeRequest,
    result: &EffectResult,
    now: Time,
) {
    let (ticket, project) = (request.ticket(), request.project());
    match result {
        EffectResult::Merged => merged(state, request, now),
        EffectResult::BaseMoved => {
            if still_waiting(state, ticket) {
                rebuild(state, ticket, project, now);
            }
        }
        EffectResult::Failed(_) => {
            if still_waiting(state, ticket) {
                forge_error(state, ticket, now);
            }
        }
        EffectResult::Done => {}
    }
}

fn still_waiting(state: &State, ticket: &TicketId) -> bool {
    state
        .ticket(ticket)
        .is_some_and(|t| t.state == TicketState::Active)
}

fn merged(state: &mut State, request: &MergeRequest, now: Time) {
    let (ticket, project) = (request.ticket(), request.project());
    if let Some(p) = state.project_mut(project) {
        p.set_main(request.candidate().clone(), request.tree().clone());
    }
    state.emit(
        &format!("ticket/{ticket}"),
        EventKind::MergeMerged,
        json!({ "commit": request.candidate().as_str() }),
        Actor::Kernel,
        now,
    );
    leave(state, ticket, now);
    let open = state.ticket(ticket).is_some_and(|t| !t.state.is_closed());
    if open {
        close_done(state, ticket, Some(request.candidate().clone()), now);
    }
    state.queue_effect(
        EffectKind::ForgePostStatus {
            project: project.clone(),
            commit: request.candidate().clone(),
            name: "merge".to_string(),
            state: StatusState::Success,
            text: format!("{ticket} was merged by the kernel"),
        },
        now,
    );
}

/// The forge failed the merge. The change is fine; the merge is tried again with backoff,
/// and after six in a row there is an incident and a bounded wait (spec 04 section 3).
fn forge_error(state: &mut State, ticket: &TicketId, now: Time) {
    let Some(project) = project_of(state, ticket) else {
        return;
    };
    if !has_turn(state, &project, ticket) {
        pump(state, &project, now);
        return;
    }
    let Some(run) = state.ticket(ticket).and_then(|t| t.run) else {
        return;
    };
    let previous = state.run(&run).and_then(|r| {
        r.steps
            .iter()
            .rev()
            .filter_map(|s| state.step(s))
            .find(|s| matches!(s.spec, StepSpec::Merge))
            .map(|s| s.env_failures_in_row)
    });
    let profile = current_profile(state, ticket);
    let Some(again) = append(state, &run, StepSpec::Merge, profile, Vec::new(), now) else {
        return;
    };
    if let Some(s) = state.step_mut(&again) {
        s.env_failures_in_row = previous.unwrap_or(0);
    }
    retry::environment(state, &again, EnvDetail::ForgeError, &Facts::none(), now);
}
