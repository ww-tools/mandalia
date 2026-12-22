//! The replay log (spec 04 section 13, 09-determinism 2.11): everything that changes the state
//! is one `Input` applied by one function, `apply_input`, whether it happens live or in a
//! replay. The live engine writes each input as a `ReplayRow` in the same transaction as its
//! changes; `replay` reads rows back and applies them with the same function, so the state
//! it rebuilds is the one the engine had.

use crate::phases::Phase;
use domain::apply;
use domain::command::{Command, Reply};
use domain::state::{EntityRef, State};
use domain::time::Time;
use serde::{Deserialize, Serialize};
use store::ReplayRow;

/// One thing that happened to the state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    /// A command from a person, a runner, an adapter or the engine.
    Command(Command),
    /// A tick phase that works on the state and the time alone.
    Phase(Phase),
}

/// The one function that changes a state, live and in replay.
pub(crate) fn apply_input(state: &mut State, input: Input, at: Time) -> Reply {
    match input {
        Input::Command(command) => apply::apply(state, command, at),
        Input::Phase(phase) => {
            // Time never runs backwards inside a state, as in `apply`.
            let now = at.max(state.clock());
            run_phase(state, phase, now);
            Reply::Done
        }
    }
}

fn run_phase(state: &mut State, phase: Phase, now: Time) {
    match phase {
        Phase::Ingest => apply::begin_tick(state, now),
        Phase::Expire => apply::expire(state, now),
        Phase::Advance => apply::advance_phase(state, now),
        Phase::Schedule => apply::schedule(state, now),
        Phase::Services => apply::services_and_schedules(state, now),
        Phase::Garbage => apply::garbage(state, now),
        Phase::Invariants => apply::invariants_phase(state, now),
        // These two send commands; they never reach here (they are not recorded as phases).
        Phase::Outbox | Phase::Housekeeping => {}
    }
}

// ------------------------------------------------------------------------- replay

/// Why a log could not be replayed.
#[derive(Debug, PartialEq, Eq)]
pub enum ReplayError {
    /// Row number `row` (counting from 0) is not an input this program understands.
    Unreadable { row: usize, why: String },
    /// After row `row` the state's tick count is not the one the row was recorded under: the
    /// log does not belong to the state it was started from.
    Diverged {
        row: usize,
        expected: u64,
        found: u64,
    },
}

impl ReplayError {
    pub fn plain(&self) -> String {
        match self {
            ReplayError::Unreadable { row, why } => {
                format!(
                    "The recorded step number {} cannot be read ({why}).",
                    row + 1
                )
            }
            ReplayError::Diverged { row, .. } => format!(
                "The recorded steps do not fit the starting point: they stop agreeing at step {}.",
                row + 1
            ),
        }
    }
}

/// Applies the recorded inputs, in order, to `start`, and returns the state they lead to.
pub fn replay(start: State, rows: &[ReplayRow]) -> Result<State, ReplayError> {
    let mut state = start;
    for (row, recorded) in rows.iter().enumerate() {
        let input: Input =
            serde_json::from_str(&recorded.input).map_err(|e| ReplayError::Unreadable {
                row,
                why: e.to_string(),
            })?;
        apply_input(&mut state, input, recorded.at);
        // Nothing reads the tracker in a replay; keep it from growing.
        drop(state.take_changes());
        if state.tick_number() != recorded.tick {
            return Err(ReplayError::Diverged {
                row,
                expected: recorded.tick,
                found: state.tick_number(),
            });
        }
    }
    Ok(state)
}

/// True when the two states serialise to the same bytes.
pub fn same_bytes(a: &State, b: &State) -> bool {
    match (serde_json::to_string(a), serde_json::to_string(b)) {
        (Ok(x), Ok(y)) => x == y,
        (Err(_), _) | (_, Err(_)) => false,
    }
}

/// What differs between two states, by row. Empty when they are the same.
pub fn differences(a: &State, b: &State) -> Vec<String> {
    let mut refs = a.entity_refs();
    for r in b.entity_refs() {
        if !refs.contains(&r) {
            refs.push(r);
        }
    }
    refs.push(EntityRef::Meta);
    let text = |s: &State, r: &EntityRef| s.entity(r).and_then(|e| serde_json::to_string(&e).ok());
    let mut out: Vec<String> = refs
        .iter()
        .filter(|r| text(a, r) != text(b, r))
        .map(|r| format!("{r:?}"))
        .collect();
    if out.is_empty() && !same_bytes(a, b) {
        out.push("something outside the stored rows".to_string());
    }
    out
}

#[cfg(test)]
/// The result of replaying a log and checking it against the state the engine had.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Comparison {
    pub identical: bool,
    /// The rows that differ, when they do.
    pub differences: Vec<String>,
}

#[cfg(test)]
/// Replays `rows` from `start` and compares the result with `expected`, byte for byte.
pub(crate) fn replay_and_compare(
    start: State,
    rows: &[ReplayRow],
    expected: &State,
) -> Result<Comparison, ReplayError> {
    let got = replay(start, rows)?;
    let identical = same_bytes(&got, expected);
    Ok(Comparison {
        identical,
        differences: if identical {
            Vec::new()
        } else {
            differences(&got, expected)
        },
    })
}
