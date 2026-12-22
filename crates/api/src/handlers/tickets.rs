//! Requests and tasks.

use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::{newest_first, page};
use crate::logs::redact;
use crate::types::*;
use crate::views::{self, detail, summary};
use adapters::repos::Repos;
use domain::command::{Command, NewKind, NewTicket, Reply};
use domain::model::ticket::{Ticket, TicketState};
use domain::output::Criterion;
use domain::state::State;
use domain::types::{Profile, ProjectId, TicketId};
use std::time::Duration;

const MAX_TITLE: usize = 200;
const MAX_TEXT: usize = 32 * 1024;
const MAX_CRITERIA: usize = 32;

fn id(call: &mut Call) -> Result<TicketId, ApiError> {
    call.id("id", "ticket", |t| TicketId::parse(t).ok())
}

pub fn find<'a>(state: &'a State, id: &TicketId) -> Result<&'a Ticket, ApiError> {
    state
        .ticket(id)
        .ok_or_else(|| ApiError::not_found("There is no such request."))
}

fn shown(app: &App, call: &mut Call, id: &TicketId) -> Result<TicketSummary, ApiError> {
    let state = app.state();
    let ticket = find(&state, id)?;
    call.concerns("ticket", id);
    if let Some(run) = &ticket.run {
        call.concerns("run", run);
    }
    summary(app, &state, ticket)
}

/// The project a list is asked to keep to, from `project` in the address.
pub(crate) fn project_asked_for(call: &Call) -> Result<Option<ProjectId>, ApiError> {
    call.query
        .get("project")
        .map(|text| {
            ProjectId::parse(text)
                .map_err(|_| ApiError::bad_request("That project id is not written right."))
        })
        .transpose()
}

pub fn list(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let project = project_asked_for(call)?;
    let stage = call.query.get("state");
    if stage.is_some_and(|s| !views::STAGES.contains(&s.as_str())) {
        return Err(ApiError::bad_request("That is not one of the states."));
    }
    let needs_human = match call.query.get("needs_human").map(String::as_str) {
        None => None,
        Some("true") => Some(true),
        Some("false") => Some(false),
        Some(_) => return Err(ApiError::bad_request("Say true or false.")),
    };
    let state = app.state();
    let mut chosen: Vec<(String, &Ticket)> = state
        .tickets()
        .values()
        .filter(|t| project.as_ref().is_none_or(|p| &t.project == p))
        .filter(|t| stage.is_none_or(|s| views::stage(&state, t) == s))
        .filter(|t| {
            needs_human.is_none_or(|want| {
                let waits = t.needs_human() || views::waiting_approval(&state, t).is_some();
                waits == want
            })
        })
        .map(|t| {
            let created = u64::try_from(t.created.millis()).unwrap_or(0);
            (format!("{}.{}", newest_first(created), t.id), t)
        })
        .collect();
    // Only the page is turned into summaries: each one reads the store.
    let limit = crate::handlers::limit(call)?;
    chosen.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(after) = call.query.get("after") {
        chosen.retain(|(key, _)| key > after);
    }
    chosen.truncate(limit + 1);
    let items = chosen
        .into_iter()
        .map(|(key, t)| Ok((key, summary(app, &state, t)?)))
        .collect::<Result<Vec<_>, ApiError>>()?;
    page(call, items)
}

pub fn one(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = id(call)?;
    let state = app.state();
    Answer::json(&detail(app, &state, find(&state, &id)?)?)
}

fn given(value: Option<String>, key: &str) -> Result<String, ApiError> {
    value
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| ApiError::invalid(&[(key.to_string(), "This is needed.".to_string())]))
}

fn criterion(body: CriterionBody) -> Result<Criterion, ApiError> {
    let says = body.says.unwrap_or_default();
    Ok(match body.kind.as_str() {
        "command" => Criterion::Command {
            run: given(body.run, "criteria")?,
            says,
        },
        "test" => Criterion::Test {
            selector: given(body.selector, "criteria")?,
            says,
            fails_on: None,
        },
        "artifact" => Criterion::Artifact {
            name: given(body.name, "criteria")?,
            shows: says,
        },
        "judgement" => Criterion::Judgement {
            text: given(Some(says), "criteria")?,
        },
        _ => return Err(ApiError::bad_request("That is not a kind of check.")),
    })
}

fn profile(effort: &str) -> Result<Profile, ApiError> {
    match effort {
        "small" => Ok(Profile::Small),
        "standard" => Ok(Profile::Standard),
        "large" => Ok(Profile::Large),
        _ => Err(ApiError::bad_request("That is not a level of effort.")),
    }
}

pub fn create(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let body: CreateTicketBody = call.json()?;
    let project = ProjectId::parse(&body.project)
        .map_err(|_| ApiError::bad_request("That project id is not written right."))?;
    let done_when = body.done_when.unwrap_or_default();
    let structured = body.criteria.unwrap_or_default();
    if body.title.len() > MAX_TITLE * 4
        || body.body.len() > MAX_TEXT
        || done_when.len() + structured.len() > MAX_CRITERIA
    {
        return Err(ApiError::too_large());
    }
    let mut criteria = structured
        .into_iter()
        .map(criterion)
        .collect::<Result<Vec<_>, _>>()?;
    criteria.extend(
        done_when
            .into_iter()
            .map(|text| Criterion::Judgement { text }),
    );
    let mut new = NewTicket::change(project, &body.title, criteria);
    new.body = body.body;
    new.profile = profile(&body.effort)?;
    match body.kind.as_deref() {
        None | Some("change") => {}
        Some("task") => {
            new.kind = NewKind::Task {
                artifact: given(body.artifact, "artifact")?,
                review: false,
            };
        }
        Some(_) => return Err(ApiError::bad_request("That is not a kind of request.")),
    }
    let problems: Vec<(String, String)> = new
        .problems()
        .into_iter()
        .map(|p| (p.path, p.message))
        .collect();
    match app.send(call, Command::CreateTicket(Box::new(new)))? {
        Reply::Created(id) => Answer::json(&shown(app, call, &id)?),
        Reply::Duplicate(id) => {
            call.concerns("ticket", &id);
            Err(
                ApiError::new(409, "duplicate_request", "This has already been asked for.")
                    .with("ticket", id.to_string()),
            )
        }
        Reply::Refused(refusal) | Reply::Late(refusal) => {
            let mut error = ApiError::from(&refusal);
            if error.code == "validation_failed" && !problems.is_empty() {
                error = ApiError::invalid(&problems);
            }
            Err(error)
        }
        Reply::Done
        | Reply::RunStarted(_)
        | Reply::Drafted(_)
        | Reply::Imported { .. }
        | Reply::Assignments(_)
        | Reply::Cancellations(_) => Err(ApiError::server("The request was not filed.")),
    }
}

pub fn cancel(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = id(call)?;
    app.submit(call, Command::CancelTicket { ticket: id.clone() })?;
    let ticket = shown(app, call, &id)?;
    Answer::json(&TicketOnly { ticket })
}

/// The request's words with the change that was asked for added, once.
pub(crate) fn with_change(body: &str, change: &str) -> Result<String, ApiError> {
    let suffix = format!("\n\nChange asked for: {change}");
    let next = if body.ends_with(&suffix) {
        body.to_string()
    } else {
        format!("{body}{suffix}")
    };
    if next.len() > MAX_TEXT {
        return Err(ApiError::too_large());
    }
    Ok(next)
}

/// Tries a parked request again; `change` is added to what was asked.
pub(crate) fn try_again(
    app: &App,
    call: &mut Call,
    id: &TicketId,
    change: Option<&str>,
) -> Result<(), ApiError> {
    let state = app.state();
    let ticket = find(&state, id)?;
    let change = change.map(str::trim).filter(|c| !c.is_empty());
    let body = change
        .map(|change| with_change(&ticket.body, change))
        .transpose()?;
    app.submit(
        call,
        Command::RestartTicket {
            ticket: id.clone(),
            body,
            criteria: None,
        },
    )?;
    Ok(())
}

pub fn restart(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = id(call)?;
    let body: RestartBody = call.json()?;
    try_again(app, call, &id, body.change.as_deref())?;
    Answer::json(&shown(app, call, &id)?)
}

/// Files the request that takes a published change back.
pub fn undo(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = id(call)?;
    let state = app.state();
    let ticket = find(&state, &id)?;
    let existing = views::revert_of(&state, ticket).map(|t| t.id.clone());
    let filed = if let Some(filed) = existing {
        filed
    } else {
        let Some(commit) = ticket
            .merged_commit
            .as_ref()
            .filter(|_| ticket.state == TicketState::Done)
        else {
            return Err(ApiError::conflict("Only published work can be taken back."));
        };
        let check = Criterion::Command {
            run: format!("git log --grep='This reverts commit {commit}' --format=%H | grep -q ."),
            says: "The published change has been taken back.".to_string(),
        };
        let mut new = NewTicket::change(
            ticket.project.clone(),
            &views::undo_title(ticket),
            vec![check],
        );
        new.body = format!(
            "Take back the change published for {id} by reverting commit {commit}. Keep the message git writes for a revert."
        );
        new.discovered_from = Some(id.clone());
        match app.submit(call, Command::CreateTicket(Box::new(new)))? {
            Reply::Created(filed) | Reply::Duplicate(filed) => filed,
            Reply::Done
            | Reply::RunStarted(_)
            | Reply::Drafted(_)
            | Reply::Imported { .. }
            | Reply::Assignments(_)
            | Reply::Cancellations(_)
            | Reply::Late(_)
            | Reply::Refused(_) => return Err(ApiError::server("The request was not filed.")),
        }
    };
    let ticket = shown(app, call, &filed)?;
    Answer::json(&TicketOnly { ticket })
}

/// How long one request of git may take for this.
const DIFF_LIMIT: Duration = Duration::from_secs(30);

/// What the request changed: bounded, and cleaned of keys like a log.
pub fn diff(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = call.id("id", "ticket", |t| TicketId::parse(t).ok())?;
    let (project, merged) = {
        let state = app.state();
        let ticket = find(&state, &id)?;
        (ticket.project.clone(), ticket.merged_commit.clone())
    };
    let secrets = app.logs.secrets();
    let change = Repos::new(&app.config.root, DIFF_LIMIT)
        .ticket_change(&project, &id, merged.as_ref(), &|bytes| {
            redact(bytes, &secrets)
        })
        .map_err(|_| ApiError::server("The change could not be read."))?;
    Answer::json(&TicketDiff {
        ticket: id.to_string(),
        commit: change.commit.map(|c| c.to_string()),
        files: change
            .files
            .into_iter()
            .map(|f| DiffFile {
                path: f.path,
                added: f.added,
                removed: f.removed,
                patch: f.patch,
                cut: f.cut,
            })
            .collect(),
        left_out: change.left_out,
    })
}
