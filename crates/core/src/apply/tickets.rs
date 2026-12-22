//! Tickets: creation with the definition of ready, the near-duplicate refusal, questions,
//! cancel, park and restart (spec 04 sections 1 and 10).

use super::runs::cancel_run;
use super::{Handled, refuse};
use crate::command::{NewKind, NewTicket, RefusalCode, Reply};
use crate::model::effect::EffectKind;
use crate::model::event::{Actor, EventKind};
use crate::model::registry::{EvalCase, EvalOutcome};
use crate::model::ticket::{
    Answer, Assignee, ParkInfo, QuestionData, Ticket, TicketKind, TicketState,
};
use crate::model::wait::{OnTimeout, WaitSubject};
use crate::output::{Criterion, Discovered, Question, WorkKind};
use crate::state::State;
use crate::time::Span;
use crate::time::Time;
use crate::types::{ProjectId, TicketId};
use serde_json::json;

/// What creating a ticket did.
pub(crate) enum Created {
    New(TicketId),
    Duplicate(TicketId),
}

impl Created {
    fn reply(self) -> Reply {
        match self {
            Created::New(id) => Reply::Created(id),
            Created::Duplicate(id) => Reply::Duplicate(id),
        }
    }
}

pub(super) fn create(state: &mut State, new: NewTicket, now: Time) -> Handled {
    create_ticket(state, new, now).map(Created::reply)
}

fn kind_of(new: &NewKind) -> TicketKind {
    match new {
        NewKind::Change => TicketKind::Change,
        NewKind::Task { artifact, review } => TicketKind::Task {
            artifact: artifact.clone(),
            review: *review,
        },
        NewKind::Question {
            options,
            recommended,
            deadline,
            reversible,
            asked_by,
        } => TicketKind::Question(QuestionData {
            options: options.clone(),
            recommended: *recommended,
            deadline: *deadline,
            reversible: *reversible,
            asked_by: asked_by.clone(),
            answer: None,
        }),
        NewKind::Todo => TicketKind::Todo,
    }
}

/// The definition of ready, the duplicate check, then the ticket (spec 04 section 1).
pub(crate) fn create_ticket(
    state: &mut State,
    new: NewTicket,
    now: Time,
) -> Result<Created, crate::command::Refusal> {
    if state.active_project(&new.project).is_none() {
        return refuse(
            RefusalCode::UnknownProject,
            format!("no project {}", new.project),
        );
    }
    if let Some(problem) = new.problems().first() {
        return refuse(
            RefusalCode::NotReady,
            format!("{}: {}", problem.path, problem.message),
        );
    }
    let mut referenced: Vec<&TicketId> = new.deps.iter().collect();
    referenced.extend(new.parent.iter().chain(new.discovered_from.iter()));
    if let NewKind::Question {
        asked_by: Some(asker),
        ..
    } = &new.kind
    {
        referenced.push(asker);
    }
    if let Some(missing) = referenced.into_iter().find(|id| state.ticket(id).is_none()) {
        return refuse(RefusalCode::UnknownTicket, format!("no ticket {missing}"));
    }
    // A ticket that waits for a cancelled one would be blocked with no wait and no end (L3),
    // and a question for a ticket that is over can never be of use.
    let dead = new.deps.iter().find(|d| {
        state
            .ticket(d)
            .is_some_and(|t| t.state == TicketState::Cancelled)
    });
    if let Some(dead) = dead {
        return refuse(
            RefusalCode::NotReady,
            format!(
                "deps: {dead} was cancelled, so a ticket that waits for it never becomes ready"
            ),
        );
    }
    if let NewKind::Question {
        asked_by: Some(asker),
        ..
    } = &new.kind
        && state.ticket(asker).is_some_and(|t| t.state.is_closed())
    {
        return refuse(
            RefusalCode::WrongState,
            format!("{asker} is already over: nothing waits for this question"),
        );
    }
    let kind = kind_of(&new.kind);
    // The same words with other choices, or with no way back, are another question: an
    // answer, or a default, given to the one must never serve the other.
    let asked = match &kind {
        TicketKind::Question(q) => {
            let choices = q.options.join(" | ");
            format!("{} | {choices} | {}", new.title, q.reversible)
        }
        TicketKind::Change | TicketKind::Task { .. } | TicketKind::Todo => new.title.clone(),
    };
    let fingerprint = crate::model::ticket::ticket_fingerprint(&asked, &new.project, kind.name());
    if let Some(existing) = find_duplicate(state, &new.project, &fingerprint, now) {
        state.emit(
            &format!("ticket/{existing}"),
            EventKind::TicketDuplicate,
            json!({ "title": new.title }),
            Actor::Kernel,
            now,
        );
        return Ok(Created::Duplicate(existing));
    }
    let Some(project) = state.project_mut(&new.project) else {
        return refuse(
            RefusalCode::UnknownProject,
            format!("no project {}", new.project),
        );
    };
    let id = project.take_ticket_id();
    let asker = match &kind {
        TicketKind::Question(q) => q.asked_by.clone(),
        TicketKind::Change | TicketKind::Task { .. } | TicketKind::Todo => None,
    };
    let human = matches!(kind, TicketKind::Question(_) | TicketKind::Todo);
    let mut ticket = Ticket::new(id.clone(), new.project, kind, &new.title, now);
    ticket.fingerprint = fingerprint;
    ticket.body = new.body;
    ticket.criteria = new.criteria;
    ticket.priority = new.priority;
    ticket.profile = new.profile;
    ticket.deps = new.deps;
    ticket.parent = new.parent;
    ticket.discovered_from = new.discovered_from;
    ticket.assignee = if human { Assignee::Human } else { new.assignee };
    ticket.path_hints = new.path_hints;
    ticket.plain_summary = new.plain_summary;
    ticket.repair = new.repair;
    state.put_ticket(id.clone(), ticket);
    state.emit(
        &format!("ticket/{id}"),
        EventKind::TicketCreated,
        json!({}),
        Actor::Kernel,
        now,
    );
    if let Some(asker) = asker {
        link_question(state, &asker, &id, now);
    }
    Ok(Created::New(id))
}

fn find_duplicate(
    state: &State,
    project: &ProjectId,
    fingerprint: &crate::types::Fingerprint,
    now: Time,
) -> Option<TicketId> {
    let window = state.policy().duplicate_window;
    state
        .tickets()
        .values()
        .filter(|t| &t.project == project && &t.fingerprint == fingerprint)
        .find(|t| match t.closed {
            None => true,
            Some(closed) => now.since(closed) < window,
        })
        .map(|t| t.id.clone())
}

/// The asking ticket waits for the question: it depends on it, and a wait records when
/// that stops (the question's own deadline with its default, or the question wait, then park).
fn link_question(state: &mut State, asker: &TicketId, question: &TicketId, now: Time) {
    let Some(q) = state.ticket(question) else {
        return;
    };
    let (deadline, on_timeout) = match &q.kind {
        TicketKind::Question(data) => match data.deadline {
            Some(at) if data.reversible => (at, OnTimeout::ApplyDefault),
            Some(_) | None => (
                now.plus(state.policy().timeouts.question_wait),
                OnTimeout::Park,
            ),
        },
        TicketKind::Change | TicketKind::Task { .. } | TicketKind::Todo => return,
    };
    if let Some(ticket) = state.ticket_mut(asker)
        && !ticket.deps.contains(question)
    {
        ticket.deps.push(question.clone());
    }
    state.add_wait(
        WaitSubject::Question(question.clone()),
        &format!("{asker} waits for an answer to {question}"),
        deadline,
        on_timeout,
    );
    state.emit(
        &format!("ticket/{question}"),
        EventKind::QuestionAsked,
        json!({ "asked_by": asker.to_string() }),
        Actor::Kernel,
        now,
    );
    set_run_waiting(state, asker);
}

fn set_run_waiting(state: &mut State, ticket: &TicketId) {
    let run = state.ticket(ticket).and_then(|t| t.run);
    if let Some(run) = run.and_then(|r| state.run_mut(&r))
        && !run.state.is_terminal()
    {
        run.state = crate::model::run::RunState::Waiting;
    }
}

/// Files the questions an agent asked as tickets that block only the asking ticket. True
/// when one was answered lately: the asker is given that answer and goes on.
pub(crate) fn file_questions(
    state: &mut State,
    asker: &TicketId,
    questions: &[Question],
    now: Time,
) -> bool {
    let Some(project) = state.ticket(asker).map(|t| t.project.clone()) else {
        return false;
    };
    let after = state.policy().question_default_after;
    let mut reused = false;
    for q in questions {
        let mut new = NewTicket::change(project.clone(), &q.text, Vec::new());
        new.kind = NewKind::Question {
            options: q.options.clone(),
            recommended: q.recommended,
            deadline: (q.reversible && after > Span::ZERO).then(|| now.plus(after)),
            reversible: q.reversible,
            asked_by: Some(asker.clone()),
        };
        if let Ok(Created::Duplicate(existing)) = create_ticket(state, new, now) {
            reused |= join_question(state, asker, &existing, now);
        }
    }
    reused
}

/// A question that was asked before. While it is open the asker waits for it too. Once it is
/// answered the asker gets the answer, but only once: asking it again needs a person.
fn join_question(state: &mut State, asker: &TicketId, question: &TicketId, now: Time) -> bool {
    let Some(q) = state.ticket(question) else {
        return false;
    };
    if !q.state.is_closed() {
        link_question(state, asker, question, now);
        return false;
    }
    let answered = matches!(&q.kind, TicketKind::Question(data) if data.answer.is_some());
    match state.ticket_mut(asker) {
        Some(t) if answered && !t.deps.contains(question) => {
            t.deps.push(question.clone());
            true
        }
        Some(_) | None => false,
    }
}

/// Files discovered work, linked to where it was found, after the duplicate check. A change
/// cannot be filed without a machine-checked criterion, so each is filed as a triage task.
pub(crate) fn file_discovered(state: &mut State, from: &TicketId, found: &[Discovered], now: Time) {
    let Some(project) = state.ticket(from).map(|t| t.project.clone()) else {
        return;
    };
    for d in found {
        let mut new = NewTicket::change(project.clone(), &d.title, Vec::new());
        new.kind = NewKind::Task {
            review: false,
            artifact: match d.kind {
                WorkKind::Change => "plan".to_string(),
                WorkKind::Task => "notes".to_string(),
            },
        };
        new.body = d.body.clone();
        new.discovered_from = Some(from.clone());
        if let Ok(Created::New(id)) = create_ticket(state, new, now) {
            state.emit(
                &format!("ticket/{id}"),
                EventKind::DiscoveredFiled,
                json!({ "from": from.to_string() }),
                Actor::Kernel,
                now,
            );
        }
    }
}

pub(super) fn import(
    state: &mut State,
    project: &ProjectId,
    tickets: Vec<NewTicket>,
    now: Time,
) -> Handled {
    let Some(p) = state.project(project) else {
        return refuse(RefusalCode::UnknownProject, format!("no project {project}"));
    };
    if !p.kernel_project {
        return refuse(
            RefusalCode::InvalidRequest,
            format!("{project} is not the kernel project: only its own backlog is imported"),
        );
    }
    for (index, new) in tickets.iter().enumerate() {
        if let Some(problem) = new.problems().first() {
            return refuse(
                RefusalCode::NotReady,
                format!(
                    "ticket {} ({}): {}: {}",
                    index + 1,
                    new.title,
                    problem.path,
                    problem.message
                ),
            );
        }
    }
    // All or nothing: a ticket the state refuses must not leave the ones before it behind.
    let mut trial = state.clone();
    let (mut created, mut duplicates) = (Vec::new(), Vec::new());
    for mut new in tickets {
        new.project = project.clone();
        match create_ticket(&mut trial, new, now)? {
            Created::New(id) => created.push(id),
            Created::Duplicate(id) => duplicates.push(id),
        }
    }
    *state = trial;
    Ok(Reply::Imported {
        created,
        duplicates,
    })
}

pub(crate) fn cancel(state: &mut State, id: &TicketId, now: Time) -> Handled {
    let Some(ticket) = state.ticket(id) else {
        return refuse(RefusalCode::UnknownTicket, format!("no ticket {id}"));
    };
    if ticket.state.is_closed() {
        return refuse(RefusalCode::WrongState, format!("{id} is already closed"));
    }
    let (run, asker, project) = (ticket.run, asking_ticket(ticket), ticket.project.clone());
    if let Some(run) = run {
        cancel_run(state, &run, now);
    }
    if let Some(t) = state.ticket_mut(id) {
        t.state = TicketState::Cancelled;
        t.closed = Some(now);
        t.run = None;
    }
    let tick = state.tick_number();
    state.meta_mut().cancelled_at.insert(id.clone(), tick);
    state.clear_waits(&WaitSubject::Question(id.clone()));
    state.clear_waits(&WaitSubject::Ticket(id.clone()));
    if let Some(change) = state.change(id).cloned() {
        state.queue_effect(
            EffectKind::ForgeCloseChange {
                project,
                ticket: change.ticket,
                why: "the ticket was cancelled".to_string(),
            },
            now,
        );
    }
    state.emit(
        &format!("ticket/{id}"),
        EventKind::TicketCancelled,
        json!({}),
        Actor::Person,
        now,
    );
    crate::pipeline::merge::leave(state, id, now);
    crate::pipeline::ticket_closed(state, id, false, now);
    // A cancelled question can never be answered: the ticket that waits on it stops waiting
    // for it and parks.
    if let Some(asker) = asker {
        if let Some(t) = state.ticket_mut(&asker) {
            t.deps.retain(|d| d != id);
        }
        park_ticket(
            state,
            &asker,
            &format!("the question {id} was cancelled"),
            Vec::new(),
            now,
        );
    }
    // Whatever else depends on a cancelled ticket can never become ready: it parks, in the
    // needs-you queue, instead of staying blocked with no wait and no deadline (L3).
    let dependents: Vec<TicketId> = state
        .tickets()
        .values()
        .filter(|t| !t.state.is_closed() && t.deps.contains(id))
        .map(|t| t.id.clone())
        .collect();
    for dependent in dependents {
        park_ticket(
            state,
            &dependent,
            &format!("{id}, which it depends on, was cancelled"),
            Vec::new(),
            now,
        );
    }
    Ok(Reply::Done)
}

fn asking_ticket(ticket: &Ticket) -> Option<TicketId> {
    match &ticket.kind {
        TicketKind::Question(q) => q.asked_by.clone(),
        TicketKind::Change | TicketKind::Task { .. } | TicketKind::Todo => None,
    }
}

/// Stops a ticket for a person to look at: nothing runs and nothing is spent (spec 04
/// section 5). It is restarted only by a person.
pub(crate) fn park_ticket(
    state: &mut State,
    id: &TicketId,
    why: &str,
    tried: Vec<String>,
    now: Time,
) {
    let Some(ticket) = state.ticket(id) else {
        return;
    };
    if ticket.state.is_closed() || ticket.state == TicketState::Parked {
        return;
    }
    let (run, project, criteria, title, body) = (
        ticket.run,
        ticket.project.clone(),
        ticket.criteria.clone(),
        ticket.title.clone(),
        ticket.body.clone(),
    );
    let findings = ticket.review_history.clone();
    if let Some(run) = run {
        cancel_run(state, &run, now);
    }
    let base = state.project(&project).and_then(|p| p.main.clone());
    if let Some(t) = state.ticket_mut(id) {
        t.state = TicketState::Parked;
        t.run = None;
        t.park = Some(ParkInfo {
            why: why.to_string(),
            tried,
            question: None,
        });
    }
    state.clear_waits(&WaitSubject::Ticket(id.clone()));
    crate::pipeline::merge::leave(state, id, now);
    state.push_eval_case(EvalCase {
        ticket: id.clone(),
        project,
        base,
        title,
        body,
        criteria,
        findings,
        outcome: EvalOutcome::Parked,
        at: now,
    });
    state.emit(
        &format!("ticket/{id}"),
        EventKind::TicketParked,
        json!({ "why": why }),
        Actor::Kernel,
        now,
    );
}

pub(super) fn answer(
    state: &mut State,
    id: &TicketId,
    choice: usize,
    note: &str,
    now: Time,
) -> Handled {
    let Some(ticket) = state.ticket(id) else {
        return refuse(RefusalCode::UnknownTicket, format!("no ticket {id}"));
    };
    let TicketKind::Question(question) = &ticket.kind else {
        return refuse(RefusalCode::NotAQuestion, format!("{id} is not a question"));
    };
    if ticket.state.is_closed() {
        return refuse(
            RefusalCode::WrongState,
            format!("{id} is already answered or cancelled"),
        );
    }
    if choice >= question.options.len() {
        return refuse(
            RefusalCode::BadAnswer,
            format!("{id} has {} options", question.options.len()),
        );
    }
    answer_with(state, id, choice, note, false, now);
    Ok(Reply::Done)
}

/// Records an answer and closes the question, which unblocks the ticket that asked it.
pub(crate) fn answer_with(
    state: &mut State,
    id: &TicketId,
    choice: usize,
    note: &str,
    by_default: bool,
    now: Time,
) {
    if let Some(ticket) = state.ticket_mut(id) {
        if let TicketKind::Question(question) = &mut ticket.kind {
            question.answer = Some(Answer {
                choice,
                note: note.to_string(),
                at: now,
                by_default,
            });
        }
        ticket.state = TicketState::Done;
        ticket.closed = Some(now);
    }
    state.clear_waits(&WaitSubject::Question(id.clone()));
    // A default that applies at the deadline is the system's doing, not a person's answer.
    let actor = if by_default {
        Actor::Kernel
    } else {
        Actor::Person
    };
    state.emit(
        &format!("ticket/{id}"),
        EventKind::TicketAnswered,
        json!({ "choice": choice, "by_default": by_default }),
        actor,
        now,
    );
}

pub(super) fn restart(
    state: &mut State,
    id: &TicketId,
    body: Option<String>,
    criteria: Option<Vec<Criterion>>,
    now: Time,
) -> Handled {
    let Some(ticket) = state.ticket(id) else {
        return refuse(RefusalCode::UnknownTicket, format!("no ticket {id}"));
    };
    if ticket.state != TicketState::Parked {
        return refuse(RefusalCode::WrongState, format!("{id} is not parked"));
    }
    let cancelled_dep = ticket.deps.iter().find(|d| {
        state
            .ticket(d)
            .is_some_and(|t| t.state == TicketState::Cancelled)
    });
    if let Some(dep) = cancelled_dep {
        return refuse(
            RefusalCode::NotReady,
            format!("{id} depends on {dep}, which was cancelled, so it would never become ready"),
        );
    }
    if matches!(ticket.kind, TicketKind::Change) {
        let effective = criteria.as_deref().unwrap_or(&ticket.criteria);
        if !effective.iter().any(Criterion::machine_checked) {
            return refuse(
                RefusalCode::NotReady,
                "criteria: a change needs at least one criterion of kind command or test",
            );
        }
    }
    state.reset_failures(id);
    let before: Vec<_> = state
        .attempts()
        .values()
        .filter(|a| a.ticket.as_ref() == Some(id))
        .map(|a| a.id)
        .collect();
    for attempt in before {
        if let Some(a) = state.attempt_mut(&attempt) {
            a.before_restart = true;
        }
    }
    if let Some(t) = state.ticket_mut(id) {
        t.state = TicketState::Open;
        t.park = None;
        t.plan_profile = None;
        t.diagnoses = 0;
        t.cost_at_restart = t.cost;
        if let Some(body) = body {
            t.body = body;
        }
        if let Some(criteria) = criteria {
            t.criteria = criteria;
        }
    }
    state.emit(
        &format!("ticket/{id}"),
        EventKind::TicketRestarted,
        json!({}),
        Actor::Person,
        now,
    );
    Ok(Reply::Done)
}
