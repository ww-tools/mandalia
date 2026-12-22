//! Numbers about the work, and problems.

use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::{newest_first, page};
use crate::types::*;
use crate::views::{self, effort, money, time};
use domain::command::Command;
use domain::model::account::Reading;
use domain::model::attempt::Attempt;
use domain::model::event::{Actor as By, EventKind};
use domain::model::infra::{Incident as Record, IncidentState};
use domain::model::ticket::{Ticket, TicketKind, TicketState};
use domain::names;
use domain::state::State;
use domain::time::Money as Micros;
use domain::types::{IncidentId, ProjectId, Role, TicketId};
use serde_json::Value;
use std::collections::BTreeMap;

const REPLAY_ROWS: usize = 500;

fn ratio(part: f64, whole: f64) -> f64 {
    if whole > 0.0 { part / whole } else { 0.0 }
}

fn built<'a>(state: &'a State, ticket: &'a Ticket) -> impl Iterator<Item = &'a Attempt> {
    state.attempts().values().filter(move |a| {
        a.ticket.as_ref() == Some(&ticket.id)
            && state.step(&a.step).and_then(|s| s.agent_role()) == Some(Role::Implement)
    })
}

/// One line of numbers over finished changes.
fn row(state: &State, key: String, changes: &[&Ticket]) -> MetricRow {
    let count = changes.len() as f64;
    let first = changes.iter().filter(|t| t.work_failures() == 0).count() as f64;
    let attempts: usize = changes.iter().map(|t| built(state, t).count()).sum();
    let cost = changes.iter().fold(Micros::ZERO, |sum, t| sum.plus(t.cost));
    let each = i64::try_from(changes.len())
        .ok()
        .filter(|n| *n > 0)
        .map_or(0, |n| cost.micros() / n);
    MetricRow {
        key,
        first_pass_rate: ratio(first, count),
        attempts_per_change: ratio(attempts as f64, count),
        cost_per_merge: money(Micros::from_micros(each)),
        samples: changes.len() as u64,
    }
}

pub fn metrics(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    let state = app.state();
    let now = app.now();
    let done: Vec<&Ticket> = state
        .tickets()
        .values()
        .filter(|t| matches!(t.kind, TicketKind::Change) && t.state == TicketState::Done)
        .collect();
    let all = row(&state, "all".to_string(), &done);
    let mut by_effort: BTreeMap<String, Vec<&Ticket>> = BTreeMap::new();
    let mut by_brief: BTreeMap<String, Vec<&Ticket>> = BTreeMap::new();
    for ticket in &done {
        by_effort
            .entry(effort(ticket.profile))
            .or_default()
            .push(ticket);
        if let Some(last) = built(&state, ticket).last() {
            by_brief
                .entry(last.brief_version.to_string())
                .or_default()
                .push(ticket);
        }
    }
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
    let rows = |groups: BTreeMap<String, Vec<&Ticket>>| {
        groups
            .into_iter()
            .map(|(key, tickets)| row(&state, key, &tickets))
            .collect()
    };
    Answer::json(&Metrics {
        first_pass_rate: all.first_pass_rate,
        attempts_per_change: all.attempts_per_change,
        cost_per_merge: all.cost_per_merge,
        queue_age_seconds: u64::try_from(oldest).unwrap_or(0),
        flake_rate: ratio(state.flakes().len() as f64, finished as f64).min(1.0),
        self_work_share: ratio(own.micros() as f64, total.micros() as f64),
        usage_windows,
        by_brief_version: rows(by_brief),
        by_effort: rows(by_effort),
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
