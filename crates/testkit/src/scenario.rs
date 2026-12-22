//! Saved scenarios (build plan 2.11): the inputs the kernel recorded in a run, written to a
//! file under `scenarios/`, so that the run can be played again from an empty state on any
//! later release. A scenario knows what it is about (an incident it must show) and the
//! digest of the state it ends in.

use domain::policy::Policy;
use domain::state::State;
use domain::time::Time;
use domain::types::sha256_hex;
use engine::{replay, same_bytes};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use store::ReplayRow;

/// One recorded input, as it is written to the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub tick: u64,
    /// Milliseconds on the clock of the run.
    pub at: i64,
    /// The input as the engine wrote it down (JSON text).
    pub input: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scenario {
    pub name: String,
    /// What happened, in a sentence.
    pub what: String,
    /// The fingerprint of the incident the run produced; replaying must produce it again.
    pub incident: String,
    pub rows: Vec<Row>,
    /// SHA-256 of the state the run ended in.
    pub digest: String,
}

/// Where the scenarios live: `scenarios/` in the root of the repository.
pub fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("scenarios")
}

fn digest_of(state: &State) -> String {
    sha256_hex(serde_json::to_string(state).unwrap_or_default().as_bytes())
}

impl Scenario {
    /// Records a run: its inputs, and the state it ended in. Fails when the inputs do not
    /// reproduce that state, so a scenario that is saved is one that replays.
    pub fn record(
        name: &str,
        what: &str,
        incident: &str,
        rows: &[ReplayRow],
        live: &State,
    ) -> Result<Scenario, String> {
        let scenario = Scenario {
            name: name.to_string(),
            what: what.to_string(),
            incident: incident.to_string(),
            rows: rows
                .iter()
                .map(|r| Row {
                    tick: r.tick,
                    at: r.at.millis(),
                    input: r.input.clone(),
                })
                .collect(),
            digest: digest_of(live),
        };
        let played = scenario.play()?;
        if !same_bytes(&played, live) {
            return Err("the recorded inputs do not reproduce the state of the run".to_string());
        }
        Ok(scenario)
    }

    /// Plays the inputs from an empty state.
    pub fn play(&self) -> Result<State, String> {
        let rows: Vec<ReplayRow> = self
            .rows
            .iter()
            .map(|r| ReplayRow {
                tick: r.tick,
                at: Time::from_millis(r.at),
                input: r.input.clone(),
            })
            .collect();
        replay(State::new(Policy::default()), &rows).map_err(|e| e.plain())
    }

    /// True when the state after playing is the one the run ended in.
    pub fn reproduces(&self, state: &State) -> bool {
        digest_of(state) == self.digest
    }

    pub fn save(&self, dir: &Path) -> Result<PathBuf, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("{}.json", self.name));
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, format!("{text}\n")).map_err(|e| e.to_string())?;
        Ok(path)
    }

    pub fn load(path: &Path) -> Result<Scenario, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Every scenario in a folder, by name.
    pub fn load_all(dir: &Path) -> Result<Vec<Scenario>, String> {
        let mut found = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Ok(found);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "json") {
                found.push(Scenario::load(&path)?);
            }
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(found)
    }
}
