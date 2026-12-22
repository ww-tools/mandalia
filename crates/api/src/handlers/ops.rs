//! Pause, services, schedules and workers.

use crate::auth::{RUNNER_TOKEN_LIFE, TokenRole};
use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::{page, system, work};
use crate::types::*;
use crate::views::{run_state, time};
use domain::command::Command;
use domain::manifest::{CatchUp, Overlap, StartSpec};
use domain::model::run::Trigger;
use domain::model::service::{Schedule, Service, ServiceHealth};
use domain::state::State;
use domain::time::Time;
use domain::types::{PipelineRef, ScheduleId, ServiceId};

/// Gives the pause or resume command; asking for what already holds changes nothing.
fn pause_or_resume(app: &App, call: &mut Call, command: Command) -> Result<Answer, ApiError> {
    app.submit(call, command)?;
    Answer::json(&system::current_status(app)?)
}

pub(crate) fn pause(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    pause_or_resume(app, call, Command::Pause)
}

pub fn resume(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    pause_or_resume(app, call, Command::Resume)
}

fn service_info(app: &App, service: &Service) -> ServiceInfo {
    let mut status = ServiceStateView {
        state: "stopped".to_string(),
        since: None,
        restarts_last_hour: None,
        reason: None,
    };
    match service.health {
        ServiceHealth::Stopped => {}
        ServiceHealth::Starting => status.state = "starting".to_string(),
        ServiceHealth::Healthy => {
            status.state = "running".to_string();
            status.since = service.instance.as_ref().map(|i| time(i.started));
        }
        ServiceHealth::Unhealthy | ServiceHealth::Broken => {
            status.state = "failing".to_string();
            status.restarts_last_hour = Some(service.restarts_in_last_hour(app.now()) as u64);
            status.reason = Some(if service.health == ServiceHealth::Broken {
                "It failed too often and is no longer started again.".to_string()
            } else {
                "It does not answer its health check.".to_string()
            });
        }
    }
    ServiceInfo {
        id: service.id.to_string(),
        project: service.project.as_ref().map(ToString::to_string),
        name: service.def.id.to_string(),
        enabled: service.enabled,
        route: service.def.route.clone(),
        port: service.def.port,
        status,
    }
}

pub fn services(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let state = app.state();
    let items = state
        .services()
        .values()
        .map(|s| (s.id.to_string(), service_info(app, s)))
        .collect();
    page(call, items)
}

fn set_service(app: &App, call: &mut Call, enabled: bool) -> Result<Answer, ApiError> {
    let id = call.id("id", "service", |t| ServiceId::parse(t).ok())?;
    app.submit(
        call,
        Command::SetService {
            id: id.clone(),
            enabled,
        },
    )?;
    let state = app.state();
    let service = state
        .services()
        .values()
        .find(|s| s.id == id)
        .ok_or_else(|| ApiError::not_found("There is no such service."))?;
    Answer::json(&service_info(app, service))
}

pub(crate) fn service_on(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    set_service(app, call, true)
}

pub(crate) fn service_off(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    set_service(app, call, false)
}

/// A daily time in words; anything else is left as the person wrote it.
fn when(cron: &str, zone: &str) -> String {
    let parts: Vec<&str> = cron.split_whitespace().collect();
    if let [minute, hour, "*", "*", "*"] = parts.as_slice()
        && let (Ok(minute), Ok(hour)) = (minute.parse::<u32>(), hour.parse::<u32>())
    {
        return format!("Every day at {hour:02}:{minute:02} ({zone})");
    }
    "On its own timetable".to_string()
}

fn schedule_info(state: &State, schedule: &Schedule) -> ScheduleInfo {
    let last_run = state
        .runs()
        .values()
        .filter(|r| {
            r.project == schedule.project && r.trigger == Trigger::Schedule(schedule.id.clone())
        })
        .max_by_key(|r| r.id)
        .map(|r| LastRun {
            at: time(r.created),
            state: run_state(r.state),
            run: r.id.to_string(),
        });
    ScheduleInfo {
        id: schedule.id.to_string(),
        project: schedule.project.to_string(),
        name: schedule.def.id.to_string(),
        cron: schedule.def.cron.to_string(),
        when: when(schedule.def.cron.source(), &schedule.def.zone.to_string()),
        enabled: schedule.enabled,
        overlap: match schedule.def.overlap {
            Overlap::Skip => "skip",
            Overlap::Queue => "queue",
        }
        .to_string(),
        catch_up: match schedule.def.catch_up {
            CatchUp::None => "none",
            CatchUp::One => "one",
        }
        .to_string(),
        last_run,
        next_at: schedule.next_due.filter(|_| schedule.enabled).map(time),
    }
}

pub fn schedules(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let state = app.state();
    let items = state
        .schedules()
        .values()
        .map(|s| (s.id.to_string(), schedule_info(&state, s)))
        .collect();
    page(call, items)
}

fn schedule_id(call: &mut Call) -> Result<ScheduleId, ApiError> {
    call.id("id", "schedule", |t| ScheduleId::parse(t).ok())
}

fn find_schedule<'a>(state: &'a State, id: &ScheduleId) -> Result<&'a Schedule, ApiError> {
    state
        .schedules()
        .values()
        .find(|s| &s.id == id)
        .ok_or_else(|| ApiError::not_found("There is no such schedule."))
}

fn set_schedule(app: &App, call: &mut Call, enabled: bool) -> Result<Answer, ApiError> {
    let id = schedule_id(call)?;
    app.submit(
        call,
        Command::SetSchedule {
            id: id.clone(),
            enabled,
        },
    )?;
    let state = app.state();
    Answer::json(&schedule_info(&state, find_schedule(&state, &id)?))
}

pub(crate) fn schedule_on(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    set_schedule(app, call, true)
}

pub(crate) fn schedule_off(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    set_schedule(app, call, false)
}

pub(crate) fn schedule_run(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = schedule_id(call)?;
    let state = app.state();
    let schedule = find_schedule(&state, &id)?;
    match &schedule.def.start {
        StartSpec::Pipeline(PipelineRef::Custom(pipeline)) => {
            work::start_run(app, call, schedule.project.clone(), pipeline.clone())
        }
        StartSpec::Pipeline(PipelineRef::Change | PipelineRef::Task)
        | StartSpec::Command(_)
        | StartSpec::Ticket(_) => Err(ApiError::conflict(
            "This schedule can only run at its own times.",
        )),
    }
}

pub fn runners(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let state = app.state();
    let now = app.now();
    // Silent for three heartbeats means gone.
    let patience = state.policy().timeouts.heartbeat.times(3);
    let items = state
        .runners()
        .values()
        .map(|r| {
            let used = state.runner_load(&r.id);
            let seen: Time = r.last_seen;
            let how = if now.since(seen) > patience {
                "offline"
            } else if used > 0 {
                "busy"
            } else {
                "idle"
            };
            let worker = Worker {
                id: r.id.to_string(),
                name: r.id.to_string(),
                builtin: r.id.as_str() == "builtin",
                labels: r.labels.clone(),
                capacity: r.capacity,
                used,
                state: how.to_string(),
                last_seen: time(seen),
            };
            (r.id.to_string(), worker)
        })
        .collect();
    page(call, items)
}

/// Shown once: only its hash is kept, and it stops working if no worker uses it in an hour.
pub(crate) fn runner_token(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    let expires = app.now().plus(RUNNER_TOKEN_LIFE);
    let token = app
        .auth
        .prune(app.now())
        .and_then(|()| app.auth.issue_token(TokenRole::Runner, None, Some(expires)))
        .map_err(|_| ApiError::server("A code could not be made."))?;
    Answer::json(&WorkerToken {
        token,
        expires_at: time(expires),
    })
}
