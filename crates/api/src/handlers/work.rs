//! Runs, attempts and their logs, files, and what happened.

use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::{limit, newest_first, page};
use crate::types::*;
use crate::views::{self, attempt_state, run_summary, sentence, step_summary, time};
use domain::command::{Command, Reply};
use domain::model::event::EventKind;
use domain::model::run::Run;
use domain::state::State;
use domain::types::{AttemptId, BlobHash, PipelineId, PipelineRef, ProjectId, RunId, TicketId};
use serde_json::Value;
use std::collections::BTreeMap;
use store::{EventQuery, Order, StoreError, StoredEvent};

const LOG_CHUNK: usize = 64 * 1024;
/// The most pages of events read to fill one page of activity.
const ACTIVITY_PAGES: usize = 20;

pub fn runs(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let state = app.state();
    let items = state
        .runs()
        .values()
        .map(|r| (newest_first(r.id.number()), run_summary(r)))
        .collect();
    page(call, items)
}

pub(crate) fn run_detail(state: &State, run: &Run) -> RunDetail {
    let s = run_summary(run);
    RunDetail {
        id: s.id,
        project: s.project,
        pipeline: s.pipeline,
        ticket: s.ticket,
        state: s.state,
        started_at: s.started_at,
        ended_at: s.ended_at,
        steps: run
            .steps
            .iter()
            .filter_map(|id| state.step(id))
            .map(|step| step_summary(run, step))
            .collect(),
    }
}

pub fn run(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = call.id("id", "run", |t| RunId::parse(t).ok())?;
    let state = app.state();
    let run = state
        .run(&id)
        .ok_or_else(|| ApiError::not_found("There is no such piece of work."))?;
    if let Some(ticket) = &run.ticket {
        call.concerns("ticket", ticket);
    }
    Answer::json(&run_detail(&state, run))
}

/// The most files of one run that are listed.
const ARTIFACTS: usize = 500;

/// What the run produced; the bytes of each are read with the route for files.
pub fn artifacts(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = call.id("id", "run", |t| RunId::parse(t).ok())?;
    let blobs = app.engine.read_store(|s| s.blobs().clone());
    let state = app.state();
    let run = state
        .run(&id)
        .ok_or_else(|| ApiError::not_found("There is no such piece of work."))?;
    if let Some(ticket) = &run.ticket {
        call.concerns("ticket", ticket);
    }
    // In the order they were made; of one that was made again, only the latest.
    let mine = state.artifacts().values().filter(|a| a.run == Some(id));
    let latest: BTreeMap<_, _> = mine.map(|a| ((a.step, &a.name), a)).collect();
    let mut artifacts = Vec::new();
    let mut left_out = 0;
    for ((step, name), artifact) in latest {
        match blobs.size(&artifact.blob) {
            Some(size_bytes) if artifacts.len() < ARTIFACTS => artifacts.push(RunArtifact {
                step: step.map_or_else(String::new, |s| s.to_string()),
                name: name.clone(),
                hash: artifact.blob.as_str().to_string(),
                size_bytes,
            }),
            Some(_) | None => left_out += 1,
        }
    }
    Answer::json(&RunArtifacts {
        run: id.to_string(),
        artifacts,
        left_out,
    })
}

/// Submits a `StartRun` and shows the run it made.
pub(crate) fn start_run(
    app: &App,
    call: &mut Call,
    project: ProjectId,
    pipeline: PipelineId,
) -> Result<Answer, ApiError> {
    let command = Command::StartRun {
        project,
        pipeline: PipelineRef::Custom(pipeline),
    };
    match app.submit(call, command)? {
        Reply::RunStarted(id) => {
            call.concerns("run", id);
            let state = app.state();
            let run = state
                .run(&id)
                .ok_or_else(|| ApiError::server("The steps were started but cannot be shown."))?;
            Answer::json(&run_summary(run))
        }
        Reply::Done
        | Reply::Created(_)
        | Reply::Duplicate(_)
        | Reply::Drafted(_)
        | Reply::Imported { .. }
        | Reply::Assignments(_)
        | Reply::Cancellations(_)
        | Reply::Late(_)
        | Reply::Refused(_) => Err(ApiError::server("The steps were not started.")),
    }
}

pub fn start(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let project = call.id("id", "project", |t| ProjectId::parse(t).ok())?;
    let pipeline = PipelineId::parse(call.param("pipeline"))
        .map_err(|_| ApiError::bad_request("That name is not written right."))?;
    let body: StartPipelineBody = call.json()?;
    if body.inputs.is_some_and(|i| !i.is_empty()) {
        return Err(ApiError::bad_request("These steps take no inputs."));
    }
    start_run(app, call, project, pipeline)
}

pub fn attempt(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = call.id("id", "attempt", |t| AttemptId::parse(t).ok())?;
    let state = app.state();
    let attempt = state
        .attempts()
        .values()
        .find(|a| a.id == id)
        .ok_or_else(|| ApiError::not_found("There is no such piece of work."))?;
    let s = views::attempt(app, &state, attempt)?;
    call.concerns("run", &s.run);
    call.concerns("step", &s.step);
    if let Some(ticket) = &s.ticket {
        call.concerns("ticket", ticket);
    }
    let step_name = state
        .step(&attempt.step)
        .map_or_else(String::new, |s| s.name.to_string());
    Answer::json(&AttemptDetail {
        id: s.id,
        ticket: s.ticket,
        run: s.run,
        step: s.step,
        number: s.number,
        role: s.role,
        state: s.state,
        started_at: s.started_at,
        ended_at: s.ended_at,
        cost: s.cost,
        summary: s.summary,
        step_name,
        workspace: None,
        exit: None,
    })
}

pub fn log(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = call.id("id", "attempt", |t| AttemptId::parse(t).ok())?;
    let from = match call.query.get("from") {
        None => 0,
        Some(text) => text
            .parse::<u64>()
            .map_err(|_| ApiError::bad_request("The place to read from is not a number."))?,
    };
    let found = app.engine.read(|s| {
        s.attempt(&id).map(|a| {
            let ticket = a.ticket.as_ref().map(ToString::to_string);
            let ended = attempt_state(a) != "running";
            (ended, a.step.to_string(), a.run.to_string(), ticket)
        })
    });
    let (finished, step, run, ticket) =
        found.ok_or_else(|| ApiError::not_found("There is no such piece of work."))?;
    call.concerns("step", &step);
    call.concerns("run", &run);
    if let Some(ticket) = &ticket {
        call.concerns("ticket", ticket);
    }
    // An attempt can end without a report; what is left of its last line is kept then.
    if finished {
        app.logs
            .finish(&id.to_string())
            .map_err(|_| ApiError::server("The log could not be kept."))?;
    }
    let (from, next, text, end) = app
        .logs
        .read(&id.to_string(), from, LOG_CHUNK)
        .map_err(|_| ApiError::server("The log could not be read."))?;
    Answer::json(&LogChunk {
        attempt: id.to_string(),
        step,
        run,
        ticket,
        from,
        next,
        text,
        done: finished && end,
    })
}

pub fn blob(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let hash = BlobHash::parse(call.param("hash"))
        .map_err(|_| ApiError::bad_request("That file name is not written right."))?;
    let blobs = app.engine.read_store(|s| s.blobs().clone());
    match blobs.get(&hash) {
        Ok(bytes) => Ok(Answer::Bytes("application/octet-stream", bytes)),
        Err(StoreError::BlobMissing(_)) => Err(ApiError::not_found("There is no such file.")),
        Err(other) => Err(ApiError::from(other)),
    }
}

/// Records the kernel keeps for itself, not worth a line for a person.
fn bookkeeping(kind: &str) -> bool {
    [
        EventKind::EffectQueued,
        EventKind::EffectDone,
        EventKind::EffectApplied,
        EventKind::UsageReading,
        EventKind::StatePruned,
        EventKind::CredentialProbe,
    ]
    .iter()
    .any(|k| k.as_str() == kind)
}

fn line(state: &State, event: &StoredEvent) -> ActivityLine {
    let about = views::about(state, &event.event.stream, &event.event.payload);
    let commit = event.event.payload.get("commit").and_then(Value::as_str);
    ActivityLine {
        seq: event.seq,
        at: time(event.event.at),
        actor: Some(views::actor(state, &event.event.actor)),
        sentence: sentence(&event.event.kind),
        project_name: about
            .project
            .as_ref()
            .map(|p| views::project_name(state, p)),
        project: about.project.map(|p| p.to_string()),
        ticket: about.ticket.map(|t| t.to_string()),
        run: about.run.map(|r| r.to_string()),
        step: about.step.map(|s| s.to_string()),
        attempt: about.attempt.map(|a| a.to_string()),
        detail: commit.map(|commit| ActivityDetail {
            kind: "change".to_string(),
            command: None,
            output: None,
            path: None,
            change: None,
            summary: Some(format!("Commit {commit}")),
            files: Some(Vec::new()),
        }),
    }
}

/// The streams that are about one ticket.
fn streams_of(state: &State, ticket: &TicketId) -> Vec<String> {
    let mut streams = vec![format!("ticket/{ticket}")];
    streams.extend(
        state
            .runs()
            .values()
            .filter(|r| r.ticket.as_ref() == Some(ticket))
            .map(|r| format!("run/{}", r.id)),
    );
    streams.extend(
        state
            .attempts()
            .values()
            .filter(|a| a.ticket.as_ref() == Some(ticket))
            .map(|a| format!("attempt/{}", a.id)),
    );
    streams
}

pub fn activity(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let limit = limit(call)?;
    let bad = || ApiError::bad_request("The address has a part that is not understood.");
    let mut cursor = match call.query.get("after") {
        None => None,
        Some(text) => Some(text.parse::<u64>().map_err(|_| bad())?),
    };
    let project = match call.query.get("project") {
        None => None,
        Some(text) => Some(ProjectId::parse(text).map_err(|_| bad())?),
    };
    let ticket = match call.query.get("ticket") {
        None => None,
        Some(text) => Some(TicketId::parse(text).map_err(|_| bad())?),
    };
    let state = app.state();
    let mut query = EventQuery {
        order: Order::Newest,
        ..EventQuery::default()
    };
    if let Some(ticket) = &ticket {
        call.concerns("ticket", ticket);
        query.streams = streams_of(&state, ticket);
    }
    let mut items = Vec::new();
    let mut next = None;
    for _ in 0..ACTIVITY_PAGES {
        let found = app.engine.read_store(|s| s.events(&query, cursor, 200))?;
        for event in &found.items {
            if items.len() == limit {
                break;
            }
            cursor = Some(event.seq);
            if bookkeeping(&event.event.kind) {
                continue;
            }
            let shown = line(&state, event);
            if project
                .as_ref()
                .is_some_and(|p| shown.project != Some(p.to_string()))
            {
                continue;
            }
            items.push(shown);
        }
        let unread = found.items.last().is_some_and(|e| Some(e.seq) != cursor);
        let more = found.next.is_some() || unread;
        next = cursor.filter(|_| more).map(|c| c.to_string());
        if items.len() == limit || !more {
            break;
        }
    }
    Answer::json(&Page { items, next })
}
