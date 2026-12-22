//! Numbers about the work, and problems.

use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::{newest_first, page};
use crate::types::*;
use crate::views::{self, money, time};
use domain::command::Command;
use domain::model::account::Reading;
use domain::model::event::{Actor as By, EventKind};
use domain::model::infra::{Incident as Record, IncidentState};
use domain::names;
use domain::state::State;
use domain::time::Money as Micros;
use domain::types::{IncidentId, ProjectId, TicketId};
use serde_json::Value;
use store::FigureLine;

const REPLAY_ROWS: usize = 500;

fn ratio(part: f64, whole: f64) -> f64 {
    if whole > 0.0 { part / whole } else { 0.0 }
}

/// A share or an average, absent while there is nothing to divide by.
fn per(part: u64, whole: u64) -> Option<f64> {
    (whole > 0).then(|| part as f64 / whole as f64)
}

/// One line of the figures, as it is shown.
pub(crate) fn row(line: &FigureLine) -> MetricRow {
    let requests = i64::try_from(line.requests).ok().filter(|n| *n > 0);
    MetricRow {
        key: line.key.clone(),
        attempts: line.attempts,
        work_failure_rate: per(line.work_failures, line.attempts),
        first_pass_rate: per(line.first_pass, line.requests),
        attempts_per_request: per(line.request_attempts, line.requests),
        cost_per_request: requests
            .map(|n| money(Micros::from_micros(line.request_cost.micros() / n))),
        cost_at_least: !line.cost_known,
        samples: line.requests,
    }
}

pub fn metrics(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    let figures = app.engine.read_store(|s| s.figures())?;
    let state = app.state();
    let now = app.now();
    let oldest = state
        .tickets()
        .values()
        .filter(|t| state.is_ready(t))
        .map(|t| now.since(t.created).millis().max(0) / 1000)
        .max()
        .unwrap_or(0);
    let finished = state.attempts().values().filter(|a| !a.is_live()).count();
    let (mut own, mut total) = (Micros::ZERO, Micros::ZERO);
    for ticket in state.tickets().values() {
        total = total.plus(ticket.cost);
        if state
            .project(&ticket.project)
            .is_some_and(|p| p.kernel_project)
        {
            own = own.plus(ticket.cost);
        }
    }
    let hold_at = 100_u32.saturating_sub(state.policy().budget.reserve_for_human_percent);
    let usage_windows = state
        .accounts()
        .values()
        .flat_map(|a| match &a.usage.reading {
            Reading::Windows(windows) => windows
                .iter()
                .map(|w| UsageWindow {
                    account: a.id.to_string(),
                    label: w.name.clone(),
                    used_percent: w.percent,
                    resets_at: Some(time(w.resets)),
                    hold_at_percent: hold_at,
                })
                .collect(),
            Reading::Money(_) | Reading::Unknown => Vec::new(),
        })
        .collect();
    let unused_after = u64::from(state.policy().unopened_after);
    let inputs = figures
        .inputs
        .iter()
        .map(|i| InputRow {
            role: format!("{:?}", i.role).to_lowercase(),
            name: i.name.clone(),
            given: i.given,
            opened: i.opened,
            unused: i.opened == 0 && i.given >= unused_after,
        })
        .collect();
    let rows = |lines: &[FigureLine]| lines.iter().map(row).collect();
    Answer::json(&Metrics {
        total: row(&figures.all),
        queue_age_seconds: u64::try_from(oldest).unwrap_or(0),
        flake_rate: ratio(state.flakes().len() as f64, finished as f64).min(1.0),
        self_work_share: ratio(own.micros() as f64, total.micros() as f64),
        usage_windows,
        by_role: rows(&figures.by_role),
        by_brief: rows(&figures.by_brief),
        by_profile: rows(&figures.by_profile),
        inputs,
    })
}

/// The request a problem is about, if it is about one.
fn about(record: &Record) -> Option<TicketId> {
    record
        .subjects
        .iter()
        .find_map(|s| TicketId::parse(s.strip_prefix("ticket/")?).ok())
}

fn shown(app: &App, state: &State, record: &Record) -> Result<Incident, ApiError> {
    let ticket = about(record);
    let project = record
        .subjects
        .iter()
        .find_map(|s| ProjectId::parse(s.strip_prefix("project/")?).ok())
        .or_else(|| {
            ticket
                .as_ref()
                .and_then(|t| state.ticket(t))
                .map(|t| t.project.clone())
        });
    let mut status = IncidentStatus {
        state: "open".to_string(),
        opened_at: time(record.first),
        cleared_at: None,
        by: None,
    };
    if record.state == IncidentState::Cleared {
        status.state = "cleared".to_string();
        let cleared = views::events_of(app, vec![format!("incident/{}", record.id)], 50)?
            .into_iter()
            .find(|e| e.event.kind == EventKind::IncidentCleared.as_str());
        status.cleared_at = Some(time(cleared.as_ref().map_or(record.last, |e| e.event.at)));
        let by_person = cleared.is_some_and(|e| e.event.actor == By::Person);
        status.by = Some(if by_person { "you" } else { names::PRODUCT }.to_string());
    }
    Ok(Incident {
        id: record.id.to_string(),
        project: project.map(|p| p.to_string()),
        ticket: ticket.map(|t| t.to_string()),
        summary: record.summary.clone(),
        cause: Some(record.detail.clone()).filter(|d| !d.is_empty()),
        key: None,
        status,
        replayable: record.replay.is_some(),
    })
}

pub fn incidents(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let state = app.state();
    let items = state
        .incidents()
        .values()
        .map(|i| Ok((newest_first(i.id.number()), shown(app, &state, i)?)))
        .collect::<Result<Vec<_>, ApiError>>()?;
    page(call, items)
}

fn incident_id(call: &mut Call) -> Result<IncidentId, ApiError> {
    call.id("id", "incident", |t| IncidentId::parse(t).ok())
}

fn find(state: &State, id: IncidentId) -> Result<&Record, ApiError> {
    state
        .incidents()
        .values()
        .find(|i| i.id == id)
        .ok_or_else(|| ApiError::not_found("There is no such problem."))
}

pub fn clear(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = incident_id(call)?;
    if let Some(ticket) = app
        .state()
        .incidents()
        .values()
        .find(|i| i.id == id)
        .and_then(about)
    {
        call.concerns("ticket", ticket);
    }
    app.submit(call, Command::ClearIncident { incident: id })?;
    let state = app.state();
    Answer::json(&shown(app, &state, find(&state, id)?)?)
}

/// The name of the recorded step, and nothing of what it carried: inputs can hold anything.
fn step_name(input: &str) -> String {
    let name = match serde_json::from_str::<Value>(input) {
        Ok(Value::String(name)) => name,
        Ok(Value::Object(map)) => map.keys().next().cloned().unwrap_or_default(),
        Ok(_) | Err(_) => String::new(),
    };
    name.replace('_', " ")
}

pub fn replay(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = incident_id(call)?;
    let state = app.state();
    let record = find(&state, id)?;
    let ticket = about(record);
    if let Some(ticket) = &ticket {
        call.concerns("ticket", ticket);
    }
    let range = record
        .replay
        .ok_or_else(|| ApiError::not_found("Nothing was recorded for this problem."))?;
    let rows = app
        .engine
        .read_store(|s| s.replay_rows(range.from_tick, range.to_tick, None, REPLAY_ROWS))?;
    let steps = rows
        .items
        .iter()
        .map(|row| ReplayStep {
            at: time(row.at),
            sentence: format!("{} took a step.", names::PRODUCT),
            detail: Some(step_name(&row.input)).filter(|n| !n.is_empty()),
        })
        .collect();
    Answer::json(&IncidentReplay {
        incident: id.to_string(),
        ticket: ticket.map(|t| t.to_string()),
        steps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_with_nothing_to_divide_by_has_no_rates_and_an_unknown_cost_says_at_least() {
        let mut line = FigureLine {
            key: "all".into(),
            attempts: 0,
            work_failures: 0,
            requests: 0,
            first_pass: 0,
            request_attempts: 0,
            request_cost: Micros::ZERO,
            cost_known: true,
        };
        let empty = row(&line);
        assert!(empty.work_failure_rate.is_none() && empty.first_pass_rate.is_none());
        assert!(empty.attempts_per_request.is_none() && empty.cost_per_request.is_none());
        assert!(!empty.cost_at_least);
        line.requests = 2;
        line.request_cost = Micros::from_micros(3_000_000);
        line.cost_known = false;
        let two = row(&line);
        assert_eq!(two.cost_per_request.map(|m| m.amount), Some(1.5));
        assert!(two.cost_at_least);
    }
}
