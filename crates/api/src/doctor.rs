//! The check registry and doctor: one list of checks and one function that runs them, used by
//! `GET /doctor`, `GET /about` and the command line. A check changes nothing; some have a
//! repair that changes nothing the person chose.

use crate::settings::{self, CONFIG_FILE, Effective};
use crate::start;
use crate::vault::Vault;
use domain::time::Time;
use engine::Engine;
use serde_json::Value;
use setup::model::{Check, Verdict};
use std::path::Path;

/// What the checks look at.
pub struct Facts<'a> {
    pub engine: &'a Engine,
    pub root: &'a Path,
    pub env: &'a [(String, String)],
    pub engine_digest: &'a str,
    pub web_dir: &'a Path,
    pub vault: &'a Vault,
    pub now: Time,
}

type Outcome = (Verdict, String);
type Run = fn(&Facts<'_>) -> Outcome;
type Repair = fn(&Facts<'_>) -> Result<(), String>;

pub struct Entry {
    pub id: &'static str,
    pub title: &'static str,
    run: Run,
    /// What the repair changes, and the repair.
    repair: Option<(&'static str, Repair)>,
}

/// Every check, in the order they are shown.
pub(crate) const REGISTRY: &[Entry] = &[
    Entry {
        id: "settings",
        title: "Settings file",
        run: file_is_sound,
        repair: None,
    },
    Entry {
        id: "settings-running",
        title: "Settings in use",
        run: running_matches,
        repair: Some(("Uses the settings in the file again.", apply_again)),
    },
    Entry {
        id: "credentials",
        title: "Keys",
        run: keys_present,
        repair: None,
    },
    Entry {
        id: "backups",
        title: "Backups",
        run: backups,
        repair: Some(("Makes a backup now.", back_up)),
    },
    Entry {
        id: "work",
        title: "Work is moving",
        run: ticking,
        repair: None,
    },
    Entry {
        id: "interface",
        title: "The window's pages",
        run: pages,
        repair: None,
    },
    Entry {
        id: "engine",
        title: "Version",
        run: digest,
        repair: None,
    },
];

fn read(facts: &Facts<'_>) -> Result<Effective, settings::Problems> {
    let text = settings::read_file(&facts.root.join(CONFIG_FILE)).map_err(|_| {
        vec![(
            String::new(),
            "The settings file could not be read.".to_string(),
        )]
    })?;
    settings::effective(&text, facts.env)
}

fn file_is_sound(facts: &Facts<'_>) -> Outcome {
    match read(facts) {
        Ok(found) => (
            Verdict::Pass,
            format!("Fingerprint {}.", config::fingerprint(&found.config)),
        ),
        Err(problems) => {
            let list: Vec<String> = problems
                .iter()
                .map(|(key, message)| format!("{key}: {message}"))
                .collect();
            (Verdict::Fail, list.join("; "))
        }
    }
}

/// The keys whose value in the file is not what the engine decides with.
fn drifted(facts: &Facts<'_>, found: &Effective) -> Option<Vec<String>> {
    let running = facts.engine.read(|s| s.policy().clone());
    let wanted = config::live_policy(&found.config, &running).ok()?;
    let (a, b) = (
        serde_json::to_value(&wanted).ok()?,
        serde_json::to_value(&running).ok()?,
    );
    let leaf = |v: &Value, path: &str| path.split('.').try_fold(v, |v, part| v.get(part)).cloned();
    let mut keys: Vec<String> = config::MAPPED
        .iter()
        .filter(|(field, _)| leaf(&a, field) != leaf(&b, field))
        .map(|(field, key)| match field.rsplit_once('.') {
            Some((effort, _)) if effort.starts_with("profiles.") => {
                key.replacen("profiles", effort, 1)
            }
            _ => (*key).to_string(),
        })
        .collect();
    keys.dedup();
    Some(keys)
}

fn running_matches(facts: &Facts<'_>) -> Outcome {
    let Ok(found) = read(facts) else {
        return (
            Verdict::Warn,
            "The file cannot be compared until it is correct.".to_string(),
        );
    };
    match drifted(facts, &found) {
        Some(keys) if keys.is_empty() => (Verdict::Pass, "The same as the file.".to_string()),
        Some(keys) => (
            Verdict::Fail,
            format!("These differ from the file: {}.", keys.join(", ")),
        ),
        None => (Verdict::Warn, "They could not be compared.".to_string()),
    }
}

fn apply_again(facts: &Facts<'_>) -> Result<(), String> {
    let found = read(facts).map_err(|_| "Correct the settings file first.".to_string())?;
    facts
        .engine
        .reload_settings(&found.config)
        .map(|_| ())
        .map_err(|e| e.plain())
}

fn keys_present(facts: &Facts<'_>) -> Outcome {
    let Ok(found) = read(facts) else {
        return (
            Verdict::Warn,
            "They cannot be checked until the settings file is correct.".to_string(),
        );
    };
    let Ok(stored) = facts.vault.stored() else {
        return (Verdict::Fail, "The key store cannot be read.".to_string());
    };
    let tests = facts.vault.last_tests();
    let mut missing = Vec::new();
    let mut refused = Vec::new();
    for (key, reference) in settings::references(&found.config) {
        let there = if let Some(name) = reference.strip_prefix("secret:") {
            if tests.get(name).is_some_and(|t| !t.ok) {
                refused.push(name.to_string());
            }
            stored.iter().any(|s| s == name)
        } else if let Some(name) = reference.strip_prefix("env:") {
            facts.env.iter().any(|(k, v)| k == name && !v.is_empty())
        } else {
            reference
                .strip_prefix("file:")
                .is_some_and(|p| Path::new(p).is_file())
        };
        if !there {
            missing.push(key);
        }
    }
    if !missing.is_empty() {
        (
            Verdict::Fail,
            format!("No key is there for {}.", missing.join(", ")),
        )
    } else if !refused.is_empty() {
        (
            Verdict::Warn,
            format!("The last test did not pass for {}.", refused.join(", ")),
        )
    } else {
        (
            Verdict::Pass,
            "Every key the settings name is there.".to_string(),
        )
    }
}

fn backups(facts: &Facts<'_>) -> Outcome {
    if let Ok(why) = std::fs::read_to_string(facts.root.join("start").join(start::RESTORE_FAILED)) {
        return (
            Verdict::Warn,
            format!("The last restore did not happen: {why}"),
        );
    }
    match facts.engine.read_store(|s| s.backups()) {
        Ok(all) => match all.last() {
            Some(newest) => (
                Verdict::Pass,
                format!(
                    "{} kept; the newest is from {}.",
                    all.len(),
                    newest.made.to_rfc3339()
                ),
            ),
            None => (Verdict::Warn, "There is no backup yet.".to_string()),
        },
        Err(e) => (Verdict::Fail, e.plain()),
    }
}

fn back_up(facts: &Facts<'_>) -> Result<(), String> {
    facts
        .engine
        .read_store(|s| s.backup("manual", facts.now))
        .map(|_| ())
        .map_err(|e| e.plain())
}

fn ticking(facts: &Facts<'_>) -> Outcome {
    let seconds = facts.engine.read(|s| s.policy().limits.tick_seconds);
    match facts.engine.last_tick() {
        Some(report)
            if facts.now.since(report.at).millis() <= i64::from(seconds).saturating_mul(3_000) =>
        {
            (Verdict::Pass, "Work is looked at on time.".to_string())
        }
        Some(_) => (
            Verdict::Fail,
            "Work has not moved on for a while.".to_string(),
        ),
        None => (Verdict::Warn, "Work has not started yet.".to_string()),
    }
}

fn pages(facts: &Facts<'_>) -> Outcome {
    if facts.web_dir.join("index.html").is_file() {
        (Verdict::Pass, "They are there.".to_string())
    } else {
        (Verdict::Fail, "They are missing.".to_string())
    }
}

fn digest(facts: &Facts<'_>) -> Outcome {
    if facts.engine_digest.is_empty() {
        (
            Verdict::Warn,
            "Which build this is cannot be told.".to_string(),
        )
    } else {
        (Verdict::Pass, format!("Build {}.", facts.engine_digest))
    }
}

fn checked(entry: &Entry, facts: &Facts<'_>) -> Check {
    let (verdict, detail) = (entry.run)(facts);
    let check = Check::new(entry.id, entry.title, verdict, detail);
    match entry.repair {
        Some((effect, _)) if check.verdict != Verdict::Pass => check.fix(effect),
        Some(_) | None => check,
    }
}

/// Runs every check.
pub fn run(facts: &Facts<'_>) -> Vec<Check> {
    REGISTRY.iter().map(|e| checked(e, facts)).collect()
}

/// Repairs one check and gives it as it is afterwards. `None`: no check by that id has a
/// repair.
pub fn repair(facts: &Facts<'_>, id: &str) -> Option<Result<Check, String>> {
    let entry = REGISTRY.iter().find(|e| e.id == id)?;
    let (_, fix) = entry.repair?;
    Some(fix(facts).map(|()| checked(entry, facts)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_check_has_its_own_id_and_a_title() {
        let ids: BTreeSet<&str> = REGISTRY.iter().map(|e| e.id).collect();
        assert_eq!(ids.len(), REGISTRY.len());
        assert!(REGISTRY.iter().all(|e| !e.title.is_empty()));
    }
}
