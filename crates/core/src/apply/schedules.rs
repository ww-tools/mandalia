//! Schedules (spec 04 section 11): a cron expression fires a pipeline, a command or a ticket
//! template. `overlap` decides what a firing does while the last run still goes; `catch_up`
//! decides what firings missed while the kernel was down become: none, or one.

use super::runs::start_custom_run;
use super::tickets::{Created, create_ticket};
use super::{Handled, refuse};
use crate::command::{NewTicket, RefusalCode, Reply};
use crate::manifest::{CatchUp, Overlap, PipelineDef, PipelineStep, StartSpec, StepKind};
use crate::model::event::{Actor, EventKind};
use crate::model::run::Trigger;
use crate::model::service::Schedule;
use crate::output::Criterion;
use crate::state::State;
use crate::time::{Span, Time};
use crate::types::{PipelineId, PipelineRef, ScheduleId, StepName};
use serde_json::json;

/// A firing seen no later than this after its time is on time; an older one was missed
/// while the kernel was not looking. Cron has minute granularity.
const ON_TIME: Span = Span::from_minutes(1);

/// The most firing times looked at in one tick.
const MAX_LOOKED_AT: u32 = 10_000;

/// Phase 5, schedules: every due firing becomes a run, a ticket, or a recorded skip.
pub(crate) fn fire_due(state: &mut State, now: Time) {
    let ids: Vec<ScheduleId> = state.schedules().keys().cloned().collect();
    for id in ids {
        if let Some(schedule) = state.schedule(&id).cloned()
            && schedule.enabled
        {
            step(state, &schedule, now);
        }
    }
}

fn step(state: &mut State, schedule: &Schedule, now: Time) {
    if schedule.queued && !is_running(state, schedule) {
        if let Some(s) = state.schedule_mut(&schedule.id) {
            s.queued = false;
        }
        fire(state, schedule, false, now);
    }
    let Some(due) = schedule.next_due.filter(|due| *due <= now) else {
        return;
    };
    let (mut missed, mut on_time) = (false, false);
    let mut at = Some(due);
    for _ in 0..MAX_LOOKED_AT {
        let Some(t) = at.filter(|t| *t <= now) else {
            break;
        };
        if now.since(t) > ON_TIME {
            missed = true;
        } else {
            on_time = true;
        }
        at = schedule.next_after(t);
    }
    if let Some(s) = state.schedule_mut(&schedule.id) {
        s.next_due = schedule.next_after(now);
    }
    if missed {
        match schedule.def.catch_up {
            CatchUp::One => fire(state, schedule, true, now),
            CatchUp::None => skipped(state, schedule, "missed while the kernel was down", now),
        }
    }
    if on_time {
        fire(state, schedule, false, now);
    }
}

fn is_running(state: &State, schedule: &Schedule) -> bool {
    state
        .schedule(&schedule.id)
        .and_then(|s| s.current_run)
        .and_then(|run| state.run(&run))
        .is_some_and(|run| !run.state.is_terminal())
}

fn skipped(state: &mut State, schedule: &Schedule, why: &str, now: Time) {
    state.emit(
        &format!("schedule/{}", schedule.id),
        EventKind::ScheduleSkipped,
        json!({ "why": why }),
        Actor::Kernel,
        now,
    );
}

/// One firing. While the last run goes, `skip` drops it and `queue` keeps one for later.
fn fire(state: &mut State, schedule: &Schedule, caught_up: bool, now: Time) {
    if is_running(state, schedule) {
        match schedule.def.overlap {
            Overlap::Skip => skipped(state, schedule, "the last run still goes", now),
            Overlap::Queue => {
                if let Some(s) = state.schedule_mut(&schedule.id) {
                    s.queued = true;
                }
                skipped(state, schedule, "queued until the last run ends", now);
            }
        }
        return;
    }
    let Some(run) = start(state, schedule, now) else {
        skipped(state, schedule, "nothing was started", now);
        return;
    };
    if let Some(s) = state.schedule_mut(&schedule.id) {
        s.last_fired = Some(now);
        s.current_run = run;
    }
    let kind = if caught_up {
        EventKind::ScheduleCaughtUp
    } else {
        EventKind::ScheduleFired
    };
    state.emit(
        &format!("schedule/{}", schedule.id),
        kind,
        json!({}),
        Actor::Kernel,
        now,
    );
}

/// Starts what the schedule starts. `Some(None)` is a ticket (no run to watch), `None` is
/// a start that did not happen (an unknown pipeline, or the ticket already exists).
fn start(state: &mut State, schedule: &Schedule, now: Time) -> Option<Option<crate::types::RunId>> {
    let trigger = Trigger::Schedule(schedule.id.clone());
    let project = &schedule.project;
    match &schedule.def.start {
        StartSpec::Pipeline(PipelineRef::Custom(id)) => {
            let def = state.project(project)?.manifest.pipeline(id)?.clone();
            start_custom_run(state, project, &def, trigger, now).map(Some)
        }
        StartSpec::Pipeline(PipelineRef::Change | PipelineRef::Task) => None,
        StartSpec::Command(run) => {
            let def = PipelineDef {
                id: PipelineId::parse("command").ok()?,
                steps: vec![PipelineStep {
                    id: StepName::parse("run").ok()?,
                    kind: StepKind::Command {
                        run: run.clone(),
                        outputs: Vec::new(),
                    },
                    needs: Vec::new(),
                    inputs: Vec::new(),
                    runner_labels: Vec::new(),
                    timeout: None,
                }],
            };
            start_custom_run(state, project, &def, trigger, now).map(Some)
        }
        StartSpec::Ticket(template) => {
            let criteria = template
                .commands
                .iter()
                .map(|run| Criterion::Command {
                    run: run.clone(),
                    says: "the command exits 0".to_string(),
                })
                .collect();
            let mut new = NewTicket::change(project.clone(), &template.title, criteria);
            new.body = template.body.clone();
            match create_ticket(state, new, now) {
                Ok(Created::New(_)) => Some(None),
                Ok(Created::Duplicate(_)) | Err(_) => None,
            }
        }
    }
}

/// A person switches a schedule. Switching it on starts counting from now: what came due
/// while it was off is not caught up.
pub(super) fn set_enabled(state: &mut State, id: &ScheduleId, enabled: bool, now: Time) -> Handled {
    let Some(schedule) = state.schedule_mut(id) else {
        return refuse(RefusalCode::UnknownSchedule, format!("no schedule {id}"));
    };
    if enabled && !schedule.enabled {
        schedule.next_due = schedule.next_after(now);
        schedule.queued = false;
    }
    schedule.enabled = enabled;
    Ok(Reply::Done)
}
