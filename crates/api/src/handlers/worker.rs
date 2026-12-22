//! The protocol the workers speak, on their own listener. A worker's token belongs to one
//! worker; it can act for no other.

use crate::auth::TokenInfo;
use crate::dispatch::{Answer, App, Call, Caller, unreadable};
use crate::error::ApiError;
use crate::logs::redact;
use crate::stream;
use crate::types::*;
use domain::command::{Command, NewRunner, Reply, Report};
use domain::model::attempt::Markers;
use domain::model::infra::ExecMode;
use domain::time::Time;
use domain::types::{AttemptId, BlobHash, RunnerId};
use serde_json::Value;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

const MAX_WAIT: Duration = Duration::from_secs(20);
const LOOK_EVERY: Duration = Duration::from_millis(50);
/// Work can become due by time alone, so look again even when nothing was recorded.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

fn token(call: &Call) -> Result<TokenInfo, ApiError> {
    match &call.caller {
        Caller::Token(t) => Ok(t.clone()),
        Caller::Nobody | Caller::Window | Caller::Shell => Err(ApiError::forbidden()),
    }
}

/// The worker named in a message, which must be the one the token belongs to.
fn own(call: &mut Call, named: &str) -> Result<RunnerId, ApiError> {
    let runner = RunnerId::parse(named).map_err(|_| unreadable())?;
    if token(call)?.runner.as_ref() != Some(&runner) {
        return Err(ApiError::forbidden());
    }
    call.concerns("runner", &runner);
    Ok(runner)
}

pub fn register(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let body: RegisterBody = call.json()?;
    let labels_fit =
        body.labels.len() <= 16 && body.labels.iter().all(|l| !l.is_empty() && l.len() <= 64);
    if !labels_fit || !(1..=64).contains(&body.capacity) || body.modes.len() > 2 {
        return Err(unreadable());
    }
    let modes = body
        .modes
        .iter()
        .map(|m| match m.as_str() {
            "container" => Ok(ExecMode::Container),
            "native" => Ok(ExecMode::Native),
            _ => Err(unreadable()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let token = token(call)?;
    // One registration at a time, so two new workers cannot be given the same name.
    let _one = app.registering();
    // Asked again under the lock: another request with this token may have just named it.
    let runner = match app.auth.runner_of(&token.hash) {
        Some(runner) => runner,
        None => {
            let mut taken: BTreeSet<RunnerId> = app.auth.bound_runners().into_iter().collect();
            app.engine
                .read(|s| taken.extend(s.runners().values().map(|r| r.id.clone())));
            (1..10_000)
                .filter_map(|n| RunnerId::parse(&format!("worker-{n}")).ok())
                .find(|id| !taken.contains(id))
                .ok_or_else(|| ApiError::conflict("There are too many workers."))?
        }
    };
    call.concerns("runner", &runner);
    app.submit(
        call,
        Command::RunnerRegister(NewRunner {
            id: runner.clone(),
            labels: body.labels,
            capacity: body.capacity,
            modes,
        }),
    )?;
    app.auth
        .bind_runner(&token.hash, &runner)
        .map_err(|_| ApiError::server("The worker could not be saved."))?;
    Answer::json(&Registered {
        runner: runner.to_string(),
    })
}

/// True when a claim made now would get work or be refused.
fn worth_asking(app: &App, command: &Command) -> bool {
    let mut copy = app.state();
    match domain::apply::apply(&mut copy, command.clone(), app.now()) {
        Reply::Assignments(found) => !found.is_empty(),
        Reply::Done
        | Reply::Created(_)
        | Reply::Duplicate(_)
        | Reply::RunStarted(_)
        | Reply::Imported { .. }
        | Reply::Cancellations(_)
        | Reply::Refused(_) => true,
    }
}

/// Holds the request until there is work, without recording anything while there is none.
fn wait_for_work(app: &App, command: &Command, wait: Duration) -> Result<(), ApiError> {
    let deadline = Instant::now() + wait;
    let mut seen = None;
    let mut looked = Instant::now();
    while !app.stopping() {
        let marker = (stream::newest(app)?, app.engine.read(|s| s.tick_number()));
        if seen != Some(marker) || looked.elapsed() >= LOOK_AGAIN {
            seen = Some(marker);
            looked = Instant::now();
            if worth_asking(app, command) {
                return Ok(());
            }
        }
        if Instant::now() >= deadline {
            return Ok(());
        }
        app.wait(LOOK_EVERY);
    }
    Ok(())
}

pub fn claim(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let body: ClaimBody = call.json()?;
    let runner = own(call, &body.runner)?;
    let command = Command::RunnerClaim { runner };
    let answered = match &call.key {
        Some(key) => app.engine.read_store(|s| s.idempotent(key))?.is_some(),
        None => false,
    };
    if !answered {
        let wait = Duration::from_millis(body.wait_ms.unwrap_or(0)).min(MAX_WAIT);
        wait_for_work(app, &command, wait)?;
    }
    let assignments = match app.submit(call, command)? {
        Reply::Assignments(found) => found,
        Reply::Done
        | Reply::Created(_)
        | Reply::Duplicate(_)
        | Reply::RunStarted(_)
        | Reply::Imported { .. }
        | Reply::Cancellations(_)
        | Reply::Refused(_) => Vec::new(),
    };
    for a in &assignments {
        call.concerns("attempt", a.attempt);
        call.concerns("step", a.step);
        call.concerns("run", a.run);
        if let Some(ticket) = &a.ticket {
            call.concerns("ticket", ticket);
        }
    }
    let assignments = assignments
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<Value>, _>>()
        .map_err(|_| ApiError::server("The work could not be written."))?;
    Answer::json(&Assignments { assignments })
}

fn attempt_id(text: &str) -> Result<AttemptId, ApiError> {
    AttemptId::parse(text).map_err(|_| unreadable())
}

pub fn heartbeat(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let body: HeartbeatBody = call.json()?;
    let runner = own(call, &body.runner)?;
    if body.progress.len() > 256 || body.running.len() > 256 {
        return Err(ApiError::too_large());
    }
    let progress = body
        .progress
        .iter()
        .map(|p| {
            let markers = Markers {
                log_bytes: p.log_bytes,
                workspace_changed: p.workspace_changed.map(Time::from_millis),
            };
            Ok((attempt_id(&p.attempt)?, markers))
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    let running = body
        .running
        .iter()
        .map(|a| attempt_id(a))
        .collect::<Result<Vec<_>, _>>()?;
    for attempt in &running {
        // Adds the attempt with its step, run and ticket to the log line.
        let _ = of(app, call, *attempt);
    }
    let stop = match app.submit(
        call,
        Command::RunnerHeartbeat {
            runner,
            progress,
            running,
        },
    )? {
        Reply::Cancellations(stop) => stop,
        Reply::Done
        | Reply::Created(_)
        | Reply::Duplicate(_)
        | Reply::RunStarted(_)
        | Reply::Imported { .. }
        | Reply::Assignments(_)
        | Reply::Refused(_) => Vec::new(),
    };
    let live = app.engine.read(|s| {
        let live = s.attempts().values().filter(|a| a.is_live());
        live.map(|a| a.id.to_string()).collect()
    });
    app.logs
        .finish_all_but(&live)
        .map_err(|_| ApiError::server("The log could not be kept."))?;
    let (cancel, unwanted): (Vec<AttemptId>, Vec<AttemptId>) = app.engine.read(|s| {
        stop.into_iter()
            .partition(|id| s.attempts().values().any(|a| a.id == *id && a.cancel))
    });
    Answer::json(&HeartbeatAnswer {
        cancel: cancel.iter().map(ToString::to_string).collect(),
        unwanted: unwanted.iter().map(ToString::to_string).collect(),
    })
}

/// The ids of an attempt, for answers and log lines.
struct Of {
    step: String,
    run: String,
    ticket: Option<String>,
    runner: RunnerId,
    live: bool,
}

fn of(app: &App, call: &mut Call, id: AttemptId) -> Option<Of> {
    call.concerns("attempt", id);
    let found = app.engine.read(|s| {
        s.attempts().values().find(|a| a.id == id).map(|a| Of {
            step: a.step.to_string(),
            run: a.run.to_string(),
            ticket: a.ticket.as_ref().map(ToString::to_string),
            runner: a.runner.clone(),
            live: a.is_live(),
        })
    })?;
    call.concerns("step", &found.step);
    call.concerns("run", &found.run);
    if let Some(ticket) = &found.ticket {
        call.concerns("ticket", ticket);
    }
    Some(found)
}

pub fn log(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let attempt = attempt_id(call.query.get("attempt").map_or("", String::as_str))?;
    let offset: u64 = call
        .query
        .get("offset")
        .and_then(|o| o.parse().ok())
        .ok_or_else(unreadable)?;
    let found = of(app, call, attempt)
        .ok_or_else(|| ApiError::not_found("There is no such piece of work."))?;
    if token(call)?.runner.as_ref() != Some(&found.runner) {
        return Err(ApiError::forbidden());
    }
    if !found.live {
        return Err(ApiError::conflict("That work has already ended."));
    }
    let stored = app
        .logs
        .append(&attempt.to_string(), offset, &call.body)
        .map_err(|_| ApiError::server("The log could not be kept."))?;
    Answer::json(&LogStored {
        stored,
        attempt: attempt.to_string(),
        step: found.step,
        run: found.run,
        ticket: found.ticket,
    })
}

/// True when every field the sender gave is one the kernel read: nothing was thrown away.
fn nothing_dropped(given: &Value, read: &Value) -> bool {
    match (given, read) {
        (Value::Object(given), Value::Object(read)) => given.iter().all(|(key, value)| {
            read.get(key)
                .map_or(value.is_null(), |r| nothing_dropped(value, r))
        }),
        (Value::Array(given), Value::Array(read)) => {
            given.len() == read.len() && given.iter().zip(read).all(|(g, r)| nothing_dropped(g, r))
        }
        _ => true,
    }
}

fn strict_report(value: &Value) -> Result<Report, ApiError> {
    let report: Report = serde_json::from_value(value.clone()).map_err(|_| unreadable())?;
    let read = serde_json::to_value(&report).map_err(|_| unreadable())?;
    if nothing_dropped(value, &read) {
        Ok(report)
    } else {
        Err(unreadable())
    }
}

/// Adds the files named beside the report to it, and gives every blob it now names.
fn take_files(report: &mut Report, files: Vec<ReportFile>) -> Result<Vec<BlobHash>, ApiError> {
    use domain::command::OutputFile;
    let extra = files
        .into_iter()
        .map(|f| {
            Ok(OutputFile {
                blob: BlobHash::parse(&f.blob).map_err(|_| unreadable())?,
                name: f.name,
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    let list = match report {
        Report::Agent(agent) => &mut agent.files,
        Report::Command { outputs, .. } => outputs,
        Report::Verify(_) | Report::MergeCandidate(_) | Report::Infra(_) => {
            return if extra.is_empty() {
                Ok(Vec::new())
            } else {
                Err(unreadable())
            };
        }
    };
    for file in extra {
        if !list.contains(&file) {
            list.push(file);
        }
    }
    Ok(list.iter().map(|f| f.blob.clone()).collect())
}

/// Every text of a report with the stored keys' values removed.
fn without(value: Value, secrets: &[String]) -> Value {
    let clean =
        |text: String| String::from_utf8_lossy(&redact(text.as_bytes(), secrets)).into_owned();
    match value {
        Value::String(text) => Value::String(clean(text)),
        Value::Array(items) => {
            Value::Array(items.into_iter().map(|v| without(v, secrets)).collect())
        }
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(k, v)| (clean(k), without(v, secrets)))
                .collect(),
        ),
        other @ (Value::Null | Value::Bool(_) | Value::Number(_)) => other,
    }
}

pub fn report(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let body: ReportBody = call.json()?;
    let runner = own(call, &body.runner)?;
    let attempt = attempt_id(&body.attempt)?;
    let secrets = app.logs.secrets();
    let mut report = strict_report(&without(body.report, &secrets))?;
    let mut files = body.files.unwrap_or_default();
    for file in &mut files {
        file.name = String::from_utf8_lossy(&redact(file.name.as_bytes(), &secrets)).into_owned();
    }
    if files.len() > 256 {
        return Err(ApiError::too_large());
    }
    let blobs = take_files(&mut report, files)?;
    let found = of(app, call, attempt);
    let answer = |accepted: bool, code: Option<String>, found: Option<Of>| {
        let (step, run, ticket) = found.map_or((None, None, None), |f| {
            (Some(f.step), Some(f.run), f.ticket)
        });
        Answer::json(&ReportAnswer {
            accepted,
            code,
            attempt: attempt.to_string(),
            step,
            run,
            ticket,
        })
    };
    let store = app.engine.read_store(|s| s.blobs().clone());
    if !blobs.iter().all(|b| store.has(b)) {
        // Not remembered: the same report is right once the file has been sent.
        call.key = None;
        return answer(false, Some("blob_missing".to_string()), found);
    }
    let reply = app.send(
        call,
        Command::RunnerReport {
            runner,
            attempt,
            report: Box::new(report),
        },
    )?;
    let code = match reply {
        Reply::Refused(refusal) => Some(refusal.code.as_str().to_string()),
        Reply::Done
        | Reply::Created(_)
        | Reply::Duplicate(_)
        | Reply::RunStarted(_)
        | Reply::Imported { .. }
        | Reply::Assignments(_)
        | Reply::Cancellations(_) => None,
    };
    if code.is_none() {
        app.logs
            .finish(&attempt.to_string())
            .map_err(|_| ApiError::server("The log could not be kept."))?;
    }
    answer(code.is_none(), code, found)
}

pub fn blob(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    // Only a registered worker may fill the disk.
    if token(call)?.runner.is_none() {
        return Err(ApiError::forbidden());
    }
    let store = app.engine.read_store(|s| s.blobs().clone());
    // A stored key's value is taken out before the file is kept, as in the logs.
    let hash = store.put(&redact(&call.body, &app.logs.secrets()))?;
    Answer::json(&Stored {
        hash: hash.to_string(),
    })
}

/// A file an earlier step stored, for a step that takes it as input.
pub fn fetch_blob(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    if token(call)?.runner.is_none() {
        return Err(ApiError::forbidden());
    }
    crate::handlers::work::blob(app, call)
}
