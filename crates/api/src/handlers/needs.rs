//! What waits for the person, and the answers to it.

use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::{page, tickets};
use crate::types::*;
use crate::views::{self, product, time};
use domain::command::Command;
use domain::model::event::EventKind;
use domain::model::run::{Executor, Step, StepState};
use domain::model::ticket::{Ticket, TicketKind, TicketState};
use domain::state::State;
use domain::time::Time;
use domain::types::{StepId, TicketId};

const MAX_NOTE: usize = 4 * 1024;

fn button(action: &str, label: &str, recommended: bool) -> Button {
    Button {
        action: action.to_string(),
        label: label.to_string(),
        recommended,
        option: None,
        effect: None,
    }
}

fn blank(
    kind: &str,
    id: String,
    state: &State,
    project: &domain::types::ProjectId,
    asked: Time,
) -> NeedsYouItem {
    NeedsYouItem {
        kind: kind.to_string(),
        id,
        project: project.to_string(),
        project_name: views::project_name(state, project),
        ticket: None,
        ticket_title: None,
        asked_at: time(asked),
        text: None,
        asker: None,
        buttons: Vec::new(),
        if_nothing: None,
        tried: None,
        cause: None,
        run: None,
        step: None,
        summary: None,
        files_changed: None,
    }
}

fn for_ticket(
    app: &App,
    state: &State,
    ticket: &Ticket,
) -> Result<Option<(Time, NeedsYouItem)>, ApiError> {
    let item = |kind: &str, asked: Time| {
        let mut item = blank(kind, ticket.id.to_string(), state, &ticket.project, asked);
        item.ticket = Some(ticket.id.to_string());
        item.ticket_title = Some(ticket.title.clone());
        item
    };
    let text = || {
        if ticket.body.trim().is_empty() {
            ticket.title.clone()
        } else {
            format!("{}\n\n{}", ticket.title, ticket.body)
        }
    };
    let found = match (&ticket.kind, ticket.state) {
        (TicketKind::Question(q), s) if !s.is_closed() => {
            let mut item = item("question", ticket.created);
            item.text = Some(text());
            item.asker = Some(product());
            item.buttons = q
                .options
                .iter()
                .enumerate()
                .map(|(index, label)| Button {
                    option: Some(index.to_string()),
                    effect: Some(String::new()),
                    ..button("answer", label, index == q.recommended)
                })
                .collect();
            item.if_nothing = q.deadline.filter(|_| q.reversible).and_then(|on| {
                Some(IfNothing {
                    option: q.recommended.to_string(),
                    label: q.options.get(q.recommended)?.clone(),
                    on: time(on),
                })
            });
            Some((ticket.created, item))
        }
        (TicketKind::Todo, s) if !s.is_closed() => {
            let mut item = item("todo", ticket.created);
            item.text = Some(text());
            item.buttons = vec![button("todo_skip", "Skip it", false)];
            Some((ticket.created, item))
        }
        (TicketKind::Change | TicketKind::Task { .. }, TicketState::Parked) => {
            let parked = views::events_of(app, vec![format!("ticket/{}", ticket.id)], 100)?
                .iter()
                .find(|e| e.event.kind == EventKind::TicketParked.as_str())
                .map_or(ticket.created, |e| e.event.at);
            let mut item = item("stuck", parked);
            let park = ticket.park.as_ref();
            item.cause = park.map(|p| p.why.clone());
            item.tried = Some(park.map_or_else(Vec::new, |p| {
                if p.tried.is_empty() {
                    vec![p.why.clone()]
                } else {
                    p.tried.clone()
                }
            }));
            item.buttons = vec![
                button("try_again", "Try again", true),
                button("change_request", "Change the request", false),
                button("cancel", "Cancel it", false),
            ];
            Some((parked, item))
        }
        _ => None,
    };
    Ok(found)
}

fn approval(
    app: &App,
    state: &State,
    step: &Step,
) -> Result<Option<(Time, NeedsYouItem)>, ApiError> {
    let Some(run) = state.run(&step.run) else {
        return Ok(None);
    };
    let asked =
        views::newest_event(app, format!("run/{}", run.id))?.map_or(run.created, |e| e.event.at);
    let mut item = blank("approval", step.id.to_string(), state, &run.project, asked);
    let ticket = run.ticket.as_ref().and_then(|id| state.ticket(id));
    item.ticket = ticket.map(|t| t.id.to_string());
    item.ticket_title = ticket.map(|t| t.title.clone());
    item.run = Some(run.id.to_string());
    item.step = Some(step.id.to_string());
    item.summary = Some(
        ticket
            .map(|t| t.plain_summary.clone())
            .filter(|p| !p.is_empty())
            .or_else(|| ticket.map(|t| t.title.clone()))
            .unwrap_or_else(|| step.name.to_string()),
    );
    item.buttons = vec![
        button("approve", "Approve", true),
        button("ask_for_changes", "Ask for changes", false),
    ];
    Ok(Some((asked, item)))
}

fn all(app: &App, state: &State) -> Result<Vec<(String, NeedsYouItem)>, ApiError> {
    let mut found = Vec::new();
    for ticket in state.tickets().values() {
        found.extend(for_ticket(app, state, ticket)?);
    }
    for run in state.runs().values() {
        for step in run.steps.iter().filter_map(|id| state.step(id)) {
            if step.executor() == Executor::Approval && step.state == StepState::Running {
                found.extend(approval(app, state, step)?);
            }
        }
    }
    let mut keyed: Vec<(String, NeedsYouItem)> = found
        .into_iter()
        .map(|(at, item)| (format!("{:020}.{}", at.millis().max(0), item.id), item))
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(keyed)
}

/// Everything that waits, oldest first.
pub fn items(app: &App, state: &State) -> Result<Vec<NeedsYouItem>, ApiError> {
    Ok(all(app, state)?.into_iter().map(|(_, item)| item).collect())
}

pub fn list(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let project = tickets::project_asked_for(call)?;
    let state = app.state();
    let mut waiting = all(app, &state)?;
    if let Some(project) = project {
        let project = project.to_string();
        waiting.retain(|(_, item)| item.project == project);
    }
    page(call, waiting)
}

/// Answers a question (`option` is its position) or a to-do (`skip`).
pub fn answer(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = call.id("id", "ticket", |t| TicketId::parse(t).ok())?;
    let body: AnswerBody = call.json()?;
    // Only the kind is looked at here: it never changes, so a repeated request makes the
    // same command again. Whether it can still be answered is the kernel's decision.
    let todo = app
        .engine
        .read(|s| s.ticket(&id).map(|t| matches!(t.kind, TicketKind::Todo)));
    let command = match todo {
        None => return Err(ApiError::not_found("There is no such request.")),
        Some(true) => match body.option.as_str() {
            "skip" => Command::CancelTicket { ticket: id.clone() },
            "done" => return Err(ApiError::conflict("A to-do cannot be marked as done yet.")),
            _ => return Err(ApiError::bad_request("That is not one of the choices.")),
        },
        Some(false) => Command::AnswerQuestion {
            ticket: id.clone(),
            choice: body
                .option
                .parse()
                .map_err(|_| ApiError::bad_request("That is not one of the choices."))?,
            note: String::new(),
        },
    };
    app.submit(call, command)?;
    Answer::json(&Answered {
        answered: id.to_string(),
        ticket: Some(id.to_string()),
    })
}

pub fn decide(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let step = call.id("step", "step", |t| StepId::parse(t).ok())?;
    let body: DecideBody = call.json()?;
    let note = body
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    if note.is_some_and(|n| n.len() > MAX_NOTE) {
        return Err(ApiError::too_large());
    }
    if body.approved && note.is_some() {
        return Err(ApiError::bad_request(
            "A note goes with asking for changes.",
        ));
    }
    let state = app.state();
    let run = state
        .step(&step)
        .and_then(|s| state.run(&s.run))
        .ok_or_else(|| ApiError::not_found("There is no such piece of work."))?;
    let (run_id, ticket) = (run.id, run.ticket.clone());
    call.concerns("run", run_id);
    if let Some(ticket) = &ticket {
        call.concerns("ticket", ticket);
    }
    if note.is_some() && ticket.is_none() {
        return Err(ApiError::invalid(&[(
            "note".to_string(),
            "These steps have no request to add a note to.".to_string(),
        )]));
    }
    // Checked before the approval is turned down: a note that does not fit would be lost.
    if let (Some(note), Some(ticket)) = (note, &ticket) {
        tickets::with_change(&tickets::find(&state, ticket)?.body, note)?;
    }
    app.submit(
        call,
        Command::Approve {
            step,
            approved: body.approved,
        },
    )?;
    // Asking for changes starts the request again with the note added.
    if let (Some(note), Some(ticket)) = (note, &ticket) {
        if let Some(key) = &mut call.key {
            key.push_str(":note");
        }
        tickets::try_again(app, call, ticket, Some(note))?;
    }
    Answer::json(&Decided {
        decided: step.to_string(),
        run: run_id.to_string(),
        ticket: ticket.map(|t| t.to_string()),
    })
}
