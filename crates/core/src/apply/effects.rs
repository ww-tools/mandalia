//! The outbox, from the state's side (L5, invariant 7): an effect is executed at least once
//! by the engine, and its recorded result is applied here exactly once, keyed by effect id.

use super::{Handled, refuse};
use crate::command::{RefusalCode, Reply};
use crate::model::effect::{EffectKind, EffectResult, EffectState};
use crate::model::event::{Actor, EventKind};
use crate::state::State;
use crate::time::Time;
use crate::types::EffectId;
use serde_json::json;

pub(super) fn done(state: &mut State, id: &EffectId, result: EffectResult, now: Time) -> Handled {
    let Some(effect) = state.effect(id) else {
        return refuse(RefusalCode::UnknownEffect, format!("no effect {id}"));
    };
    if effect.state == EffectState::Applied {
        return refuse(
            RefusalCode::WrongState,
            format!("the result of {id} was already applied"),
        );
    }
    let kind = effect.kind.clone();
    if let Some(effect) = state.effect_mut(id) {
        effect.state = EffectState::Applied;
        effect.tries = effect.tries.saturating_add(1);
    }
    state.emit(
        &format!("effect/{id}"),
        EventKind::EffectDone,
        json!({ "result": format!("{result:?}") }),
        Actor::Adapter,
        now,
    );
    apply_result(state, &kind, &result, now);
    state.emit(
        &format!("effect/{id}"),
        EventKind::EffectApplied,
        json!({}),
        Actor::Kernel,
        now,
    );
    Ok(Reply::Done)
}

/// What a result changes. Only the merge decides anything: `Merged` moves `main`, `BaseMoved`
/// rebuilds the candidate, a failure is the forge's and is tried again with backoff. Effects
/// whose outcome only matters to the world (a status, a workspace removal, a closed change
/// request) change nothing here.
fn apply_result(state: &mut State, kind: &EffectKind, result: &EffectResult, now: Time) {
    match kind {
        EffectKind::ForgeMerge(request) => {
            crate::pipeline::merge::effect_result(state, request, result, now)
        }
        EffectKind::WorkspaceRemove { ticket, .. } => {
            super::garbage::removal_result(state, ticket, result, now)
        }
        EffectKind::ServiceStart {
            service, commit, ..
        } => super::services::start_result(state, service, commit.as_ref(), result, now),
        EffectKind::ProgramInstall { name, .. } => {
            let why = match result {
                EffectResult::Failed(why) => Some(why.as_str()),
                EffectResult::Merged | EffectResult::BaseMoved | EffectResult::Done => None,
            };
            super::programs::result(state, name, why)
        }
        EffectKind::ForgeOpenChange { .. }
        | EffectKind::ForgeCloseChange { .. }
        | EffectKind::KeepCommit { .. }
        | EffectKind::ForgePostStatus { .. }
        | EffectKind::ServiceStop { .. }
        | EffectKind::ModuleEvent { .. } => {}
    }
}
