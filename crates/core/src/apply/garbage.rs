//! Garbage collection of workspaces (spec 03 section 6): the set that should exist is derived
//! from open work, and anything else is removed after a grace period. A branch with commits
//! that were never handed over is salvaged by the runner before its workspace goes (R10).

use crate::model::effect::{EffectKind, EffectResult};
use crate::model::event::{Actor, EventKind};
use crate::model::ticket::{TicketKind, TicketState};
use crate::state::State;
use crate::time::Time;
use crate::types::TicketId;
use serde_json::json;
use std::collections::BTreeSet;

/// The tickets whose workspaces should exist: those with unfinished work, or parked and
/// waiting for a person.
pub(crate) fn wanted_workspaces(state: &State) -> BTreeSet<TicketId> {
    state
        .tickets()
        .values()
        .filter(|t| {
            matches!(
                t.state,
                TicketState::Open | TicketState::Active | TicketState::Parked
            )
        })
        .filter(|t| matches!(t.kind, TicketKind::Change))
        .map(|t| t.id.clone())
        .collect()
}

/// Phase 7: a workspace nobody wants gets one removal effect once the grace period is over.
pub fn collect(state: &mut State, now: Time) {
    let wanted = wanted_workspaces(state);
    let grace = state.policy().workspace_grace;
    let known: Vec<TicketId> = state.meta().workspaces.keys().cloned().collect();
    for ticket in known {
        let Some(ws) = state.meta().workspaces.get(&ticket).cloned() else {
            continue;
        };
        if wanted.contains(&ticket) {
            if let Some(ws) = state.meta_mut().workspaces.get_mut(&ticket) {
                ws.unwanted_since = None;
            }
            continue;
        }
        let since = ws.unwanted_since.unwrap_or(now);
        if let Some(ws) = state.meta_mut().workspaces.get_mut(&ticket) {
            ws.unwanted_since = Some(since);
        }
        let waiting = ws.removal_queued || ws.retry_at.is_some_and(|t| t > now);
        if waiting || now.since(since) < grace {
            continue;
        }
        let Some(project) = state.ticket(&ticket).map(|t| t.project.clone()) else {
            continue;
        };
        // Commits that never reached main are kept under a salvage ref (R10). A step cut off
        // before its report has commits the records know nothing of, so every unfinished
        // ticket's folder is looked through.
        let salvage = state.ticket(&ticket).map(|t| t.state) != Some(TicketState::Done);
        state.queue_effect(
            EffectKind::WorkspaceRemove {
                project,
                ticket: ticket.clone(),
                salvage,
            },
            now,
        );
        if let Some(ws) = state.meta_mut().workspaces.get_mut(&ticket) {
            ws.removal_queued = true;
        }
    }
}

/// The runner answered a removal: gone, or to be tried again after the backoff.
pub(super) fn removal_result(
    state: &mut State,
    ticket: &TicketId,
    result: &EffectResult,
    now: Time,
) {
    match result {
        EffectResult::Failed(_) => {
            let retry = now.plus(state.policy().backoff.base);
            if let Some(ws) = state.meta_mut().workspaces.get_mut(ticket) {
                ws.removal_queued = false;
                ws.retry_at = Some(retry);
            }
        }
        EffectResult::Done | EffectResult::Merged | EffectResult::BaseMoved => {
            if state.meta_mut().workspaces.remove(ticket).is_some() {
                state.emit(
                    &format!("ticket/{ticket}"),
                    EventKind::WorkspaceRemoved,
                    json!({}),
                    Actor::Kernel,
                    now,
                );
            }
        }
    }
}
