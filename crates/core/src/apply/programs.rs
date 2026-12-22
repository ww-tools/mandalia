//! The program a runtime needs, as the kernel keeps it: the request to install it (an effect
//! of the outbox) and why the last try failed. Whether it is there is a fact of the disk,
//! which the adapters read.

use super::{Handled, refuse};
use crate::command::{RefusalCode, Reply};
use crate::model::effect::{EffectKind, EffectState};
use crate::state::State;
use crate::time::Time;

const NAME_MAX: usize = 40;

fn plain(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= NAME_MAX
        && !text.starts_with('.')
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
}

pub(super) fn install(
    state: &mut State,
    name: String,
    version: String,
    terms: &str,
    now: Time,
) -> Handled {
    if !plain(&name) || !plain(&version) {
        return refuse(RefusalCode::InvalidRequest, "There is no such program.");
    }
    if !state
        .terms()
        .contains_key(&format!("{name}.program@{terms}"))
    {
        return refuse(
            RefusalCode::InvalidRequest,
            "Read the terms of the program and agree to them first.",
        );
    }
    let wanted = EffectKind::ProgramInstall {
        name: name.clone(),
        version,
    };
    // By version too: an older pin that still waits must not stand in the way of a newer one.
    let waiting = state
        .effects()
        .values()
        .any(|e| e.state != EffectState::Applied && e.kind == wanted);
    if !waiting {
        state.meta_mut().program_failures.remove(&name);
        state.queue_effect(wanted, now);
    }
    Ok(Reply::Done)
}

/// What the install came to: `why` is the sentence for the person when it failed.
pub(super) fn result(state: &mut State, name: &str, why: Option<&str>) {
    let failures = &mut state.meta_mut().program_failures;
    match why {
        Some(why) => failures.insert(name.to_string(), why.to_string()),
        None => failures.remove(name),
    };
}
