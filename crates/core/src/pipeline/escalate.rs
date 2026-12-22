//! Escalation and stop-loss (spec 04 section 5, L19): after a work failure the ladder is
//! rework, a higher profile, one `diagnose` at the large profile, the plan from the diagnosis,
//! and a park at the cap. Each of the five diagnosis results is applied here by code. No
//! question ticket is made on this path (R17): only `park` reaches a person, and it does so
//! by parking the ticket.

use super::{
    Facts, agent_spec, append, close_done, current_profile, fail_step, merge, succeed_step,
};
use crate::apply::runs::cancel_run;
use crate::apply::tickets::{Created, cancel, create_ticket, park_ticket};
use crate::command::NewTicket;
use crate::escalation::{NextMove, after_work_failure};
use crate::model::effect::EffectKind;
use crate::model::event::{Actor, EventKind};
use crate::model::infra::IncidentKind;
use crate::model::run::{Step, StepSpec};
use crate::model::ticket::{TicketKind, TicketState};
use crate::model::wait::{OnTimeout, WaitSubject};
use crate::output::{AgentOutput, DiagnoseOutput, DraftRequest, Finding};
use crate::state::State;
use crate::time::Time;
use crate::types::{BlobHash, Profile, Role, StepId, TicketId};
use serde_json::json;

/// Where the rework goes: back to the step that failed (an agent that produced nothing, a
/// reviewer that produced nothing), or to a new `implement` carrying the findings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Redo {
    Same,
    Implement,
}

/// The ticket has failed on its work once more (`count_outcome` has already counted it):
/// decide what the ladder says.
pub(crate) fn work_failed(
    state: &mut State,
    step: &Step,
    ticket: &TicketId,
    findings: Option<Vec<Finding>>,
    redo: Redo,
    now: Time,
) {
    fail_step(state, &step.id);
    merge::leave(state, ticket, now);
    if let (Some(findings), Some(t)) = (findings, state.ticket_mut(ticket)) {
        t.rework = findings;
    }
    let Some(failures) = state.ticket(ticket).map(|t| t.work_failures()) else {
        return;
    };
    match after_work_failure(failures, state.policy()) {
        NextMove::Park => {
            let tried = state
                .ticket(ticket)
                .map(|t| t.rework.iter().map(|f| f.claim.clone()).collect())
                .unwrap_or_default();
            park_ticket(
                state,
                ticket,
                &format!("the work failed {failures} times"),
                tried,
                now,
            );
        }
        NextMove::Diagnose => start_diagnosis(state, step, ticket, now),
        NextMove::RaiseProfile => {
            let raised = current_profile(state, ticket).raised();
            if let Some(t) = state.ticket_mut(ticket) {
                t.plan_profile = Some(raised);
            }
            state.emit(
                &format!("ticket/{ticket}"),
                EventKind::TicketProfileRaised,
                json!({ "to": format!("{raised:?}") }),
                Actor::Kernel,
                now,
            );
            redo_step(state, step, ticket, redo, now);
        }
        NextMove::Rework | NextMove::FollowDiagnosis => redo_step(state, step, ticket, redo, now),
    }
}

/// The step that does the work again: the same kind of step, or a new `implement`.
fn redo_step(state: &mut State, step: &Step, ticket: &TicketId, redo: Redo, now: Time) {
    let profile = current_profile(state, ticket);
    let spec = match redo {
        Redo::Same => step.spec.clone(),
        Redo::Implement => restart_spec(state, ticket),
    };
    append(state, &step.run, spec, profile, Vec::new(), now);
}

/// The first step of the ticket's own pipeline, carrying what the last failure found.
fn restart_spec(state: &State, ticket: &TicketId) -> StepSpec {
    let Some(t) = state.ticket(ticket) else {
        return agent_spec(Role::Implement, None, false);
    };
    match t.kind {
        TicketKind::Task { .. } => agent_spec(Role::Perform, None, false),
        TicketKind::Change | TicketKind::Question(_) | TicketKind::Todo => {
            let blob = (!t.rework.is_empty())
                .then(|| BlobHash::of(&serde_json::to_vec(&t.rework).unwrap_or_default()));
            agent_spec(Role::Implement, blob, false)
        }
    }
}

fn start_diagnosis(state: &mut State, step: &Step, ticket: &TicketId, now: Time) {
    if let Some(t) = state.ticket_mut(ticket) {
        t.diagnoses = t.diagnoses.saturating_add(1);
    }
    append(
        state,
        &step.run,
        agent_spec(Role::Diagnose, None, false),
        Profile::Large,
        Vec::new(),
        now,
    );
}

/// A diagnosis that was not valid: it is tried once more, then the ticket parks.
pub(crate) fn diagnosis_failed(
    state: &mut State,
    step: &Step,
    ticket: &TicketId,
    reasons: Vec<String>,
    now: Time,
) {
    fail_step(state, &step.id);
    let tries = state.ticket(ticket).map_or(u8::MAX, |t| t.diagnoses);
    if u32::from(tries) <= state.policy().diagnosis_retries {
        start_diagnosis(state, step, ticket, now);
        return;
    }
    park_ticket(
        state,
        ticket,
        "the troubleshooter did not return a usable diagnosis twice",
        reasons,
        now,
    );
}

/// A text a person will read: not empty, short, no code (spec 12 section 4).
fn plain(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= 400 && !text.contains("```")
}

/// What is wrong with a diagnosis, if anything. A split needs at least two children, each a
/// valid request that waits only on an earlier one; a rewrite must still have an executable
/// criterion when the ticket is a change.
fn problems_of(state: &State, ticket: &TicketId, diagnosis: &DiagnoseOutput) -> Vec<String> {
    let mut out = Vec::new();
    let Some(t) = state.ticket(ticket) else {
        return vec!["the ticket is gone".to_string()];
    };
    match diagnosis {
        DiagnoseOutput::Rewrite {
            why,
            body,
            criteria,
        } => {
            if !plain(why) {
                out.push("the reason is empty, too long or has code".to_string());
            }
            if body.trim().is_empty() {
                out.push("a rewrite needs a new body".to_string());
            }
            let change = matches!(t.kind, TicketKind::Change);
            if change && !criteria.iter().any(|c| c.machine_checked()) {
                out.push("a rewritten change needs a command or test criterion".to_string());
            }
        }
        DiagnoseOutput::Split { why, children } => {
            if !plain(why) {
                out.push("the reason is empty, too long or has code".to_string());
            }
            if children.len() < 2 {
                out.push("a split has at least two children".to_string());
            }
            for (index, child) in children.iter().enumerate() {
                out.extend(child_problems(&t.project, index, child));
            }
        }
        DiagnoseOutput::Environment { what: why }
        | DiagnoseOutput::Cancel { why }
        | DiagnoseOutput::Park { why, .. } => {
            if !plain(why) {
                out.push("the reason is empty, too long or has code".to_string());
            }
        }
    }
    out
}

fn child_problems(
    project: &crate::types::ProjectId,
    index: usize,
    child: &DraftRequest,
) -> Vec<String> {
    let mut out: Vec<String> = child_ticket(project, index, child, &[], None)
        .problems()
        .into_iter()
        .map(|p| format!("child {}: {}: {}", index + 1, p.path, p.message))
        .collect();
    if child.after.iter().any(|after| *after >= index) {
        out.push(format!(
            "child {} waits on a later or its own request",
            index + 1
        ));
    }
    out
}

fn child_ticket(
    project: &crate::types::ProjectId,
    _index: usize,
    child: &DraftRequest,
    made: &[TicketId],
    parent: Option<&TicketId>,
) -> NewTicket {
    let mut new = NewTicket::change(project.clone(), &child.title, child.criteria.clone());
    new.body = child.body.clone();
    new.plain_summary = child.plain_summary.clone();
    new.profile = child.profile;
    new.parent = parent.cloned();
    new.deps = child
        .after
        .iter()
        .filter_map(|after| made.get(*after).cloned())
        .collect();
    new
}

/// The troubleshooter returned a result: it is checked, and then applied by code.
pub(crate) fn diagnosis_done(
    state: &mut State,
    step: &Step,
    ticket: &TicketId,
    facts: &Facts,
    now: Time,
) {
    let diagnosis = match facts.agent().and_then(|a| a.result.clone()) {
        Some(AgentOutput::Diagnose(d)) => d,
        Some(_) | None => {
            let reasons = vec!["the result is not a diagnosis".to_string()];
            diagnosis_failed(state, step, ticket, reasons, now);
            return;
        }
    };
    let problems = problems_of(state, ticket, &diagnosis);
    if !problems.is_empty() {
        diagnosis_failed(state, step, ticket, problems, now);
        return;
    }
    succeed_step(state, &step.id);
    state.emit(
        &format!("ticket/{ticket}"),
        EventKind::TicketDiagnosed,
        json!({ "result": diagnosis_name(&diagnosis) }),
        Actor::Kernel,
        now,
    );
    match diagnosis {
        DiagnoseOutput::Rewrite { body, criteria, .. } => {
            if let Some(t) = state.ticket_mut(ticket) {
                t.body = body;
                t.criteria = criteria;
                t.rework.clear();
                t.review_findings.clear();
            }
            redo_step(state, step, ticket, Redo::Implement, now);
        }
        DiagnoseOutput::Split { children, .. } => split(state, step, ticket, &children, now),
        DiagnoseOutput::Environment { what } => environment(state, step, ticket, &what, now),
        DiagnoseOutput::Cancel { .. } => {
            let _ = cancel(state, ticket, now);
        }
        DiagnoseOutput::Park { why, question } => {
            park_ticket(
                state,
                ticket,
                &why,
                vec![format!("the troubleshooter asks: {}", question.text)],
                now,
            );
        }
    }
}

fn diagnosis_name(d: &DiagnoseOutput) -> &'static str {
    match d {
        DiagnoseOutput::Rewrite { .. } => "rewrite",
        DiagnoseOutput::Split { .. } => "split",
        DiagnoseOutput::Environment { .. } => "environment",
        DiagnoseOutput::Cancel { .. } => "cancel",
        DiagnoseOutput::Park { .. } => "park",
    }
}

/// Children are made, and the parent waits for all of them with a deadline: it is done when
/// they are, and parks if one is cancelled or parked (see `settle_parents`).
fn split(state: &mut State, step: &Step, ticket: &TicketId, children: &[DraftRequest], now: Time) {
    let Some(parent) = state.ticket(ticket).cloned() else {
        return;
    };
    let mut made: Vec<TicketId> = Vec::new();
    for (index, child) in children.iter().enumerate() {
        let mut new = child_ticket(&parent.project, index, child, &made, Some(ticket));
        new.priority = parent.priority;
        match create_ticket(state, new, now) {
            // A child that duplicates the parent itself would make the parent wait for itself.
            Ok(Created::New(id) | Created::Duplicate(id)) if &id != ticket => made.push(id),
            Ok(Created::New(_) | Created::Duplicate(_)) | Err(_) => {}
        }
    }
    if made.len() < children.len() {
        let reasons = vec!["a child ticket could not be made".to_string()];
        diagnosis_failed(state, step, ticket, reasons, now);
        return;
    }
    merge::leave(state, ticket, now);
    if let Some(run) = parent.run {
        cancel_run(state, &run, now);
    }
    if state.change(ticket).is_some() {
        state.queue_effect(
            EffectKind::ForgeCloseChange {
                project: parent.project.clone(),
                ticket: ticket.clone(),
                why: "the ticket was split into smaller ones".to_string(),
            },
            now,
        );
    }
    if let Some(t) = state.ticket_mut(ticket) {
        t.state = TicketState::Open;
        t.run = None;
        t.deps.extend(made.iter().cloned());
        t.children = made.clone();
    }
    let deadline = now.plus(state.policy().timeouts.question_wait);
    state.add_wait(
        WaitSubject::Ticket(ticket.clone()),
        &format!(
            "{ticket} waits for the {} tickets it was split into",
            made.len()
        ),
        deadline,
        OnTimeout::Park,
    );
    state.emit(
        &format!("ticket/{ticket}"),
        EventKind::TicketSplit,
        json!({ "children": made.iter().map(ToString::to_string).collect::<Vec<_>>() }),
        Actor::Kernel,
        now,
    );
}

/// The environment is at fault: one incident, the failures so far are reclassified, and the
/// work is tried again when the incident clears or a bounded wait ends.
fn environment(state: &mut State, step: &Step, ticket: &TicketId, what: &str, now: Time) {
    state.reset_failures(ticket);
    if let Some(t) = state.ticket_mut(ticket) {
        t.diagnoses = 0;
    }
    let profile = current_profile(state, ticket);
    let spec = restart_spec(state, ticket);
    let deadline = now.plus(state.policy().timeouts.incident_wait);
    let again = append(state, &step.run, spec, profile, Vec::new(), now);
    let mut subjects = vec![format!("ticket/{ticket}")];
    if let Some(again) = again {
        subjects.push(format!("step/{again}"));
        hold_until(state, again, deadline);
    }
    state.open_incident(
        IncidentKind::Environment,
        &format!("diagnosis:{ticket}"),
        &format!("{ticket}: {what}"),
        subjects,
        now,
    );
}

fn hold_until(state: &mut State, step: StepId, deadline: Time) {
    if let Some(s) = state.step_mut(&step) {
        s.not_before = Some(deadline);
    }
    state.add_wait(
        WaitSubject::Step(step),
        "waiting for the environment incident to clear",
        deadline,
        OnTimeout::Requeue,
    );
}

/// Every tick: a split parent parks when a child was cancelled or parked, and is done when
/// all of them are (spec 04 section 5).
pub(crate) fn settle_parents(state: &mut State, now: Time) {
    let parents: Vec<TicketId> = state
        .tickets()
        .values()
        .filter(|t| !t.children.is_empty() && t.state == TicketState::Open)
        .map(|t| t.id.clone())
        .collect();
    for parent in parents {
        let children = state
            .ticket(&parent)
            .map(|t| t.children.clone())
            .unwrap_or_default();
        let states: Vec<(TicketId, Option<TicketState>)> = children
            .iter()
            .map(|c| (c.clone(), state.ticket(c).map(|t| t.state)))
            .collect();
        let lost = states.iter().find(|(_, s)| {
            matches!(
                s,
                None | Some(TicketState::Cancelled) | Some(TicketState::Parked)
            )
        });
        if let Some((child, _)) = lost {
            let why = format!("its child {child} was cancelled or parked");
            park_ticket(state, &parent, &why, Vec::new(), now);
        } else if states.iter().all(|(_, s)| *s == Some(TicketState::Done)) {
            close_done(state, &parent, None, now);
        }
    }
}
