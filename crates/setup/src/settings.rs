//! Writing `config.toml` and `personal.toml` (11.3 rule 9).
//!
//! The first time a file is written whole, from `render`. After that it is the
//! source of truth: setup asks `config::patch` for the keys whose rendering
//! changed since the last run and nothing else, so a comment or a hand edit
//! survives. What the last run rendered is kept in `applied.json` in setup's
//! own state folder; it is written after the file, so a run stopped in between
//! asks again for the same keys, which changes nothing the second time.

use crate::folders;
use crate::host::Host;
use crate::model::{Answers, Log, SCHEMA, check_schema, first_schema, parse_file};
use crate::render::{
    Look, look_of, personal_changes, render_personal_text, render_settings, render_settings_text,
    settings_changes,
};
use crate::steps::Tables;
use config::{Change, Config, Personal};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::PathBuf;

/// What the last run rendered. No date, no name, no credential.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Applied {
    #[serde(default = "first_schema")]
    pub schema: u32,
    pub settings: Option<Config>,
    pub look: Option<Look>,
}

impl Default for Applied {
    fn default() -> Self {
        Applied {
            schema: SCHEMA,
            settings: None,
            look: None,
        }
    }
}

impl Applied {
    fn path(host: &Host) -> PathBuf {
        host.state_dir().join("applied.json")
    }

    /// A missing file is nothing applied yet; a newer one is refused.
    pub fn load(host: &Host) -> Result<Applied, String> {
        let path = Applied::path(host);
        let text = match host.read_text(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Applied::default()),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let applied: Applied = parse_file("What setup last applied", &text)?;
        check_schema("What setup last applied", applied.schema)?;
        Ok(applied)
    }

    fn save(&self, host: &Host) -> Result<(), String> {
        let path = Applied::path(host);
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        host.make_dirs(&host.state_dir())
            .and_then(|()| host.write_if_different(&path, (text + "\n").as_bytes()))
            .map(|_| ())
            .map_err(|e| format!("{}: {e}", path.display()))
    }
}

pub fn config_path(host: &Host, answers: &Answers) -> PathBuf {
    host.instance_dir(&answers.instance.name)
        .join("config.toml")
}

pub fn personal_path(host: &Host, answers: &Answers) -> PathBuf {
    host.instance_dir(&answers.instance.name)
        .join("personal.toml")
}

/// The settings these answers ask for on this computer: the pure rendering and
/// the one place it leaves to the computer, the folder for new projects.
pub fn desired(host: &Host, answers: &Answers, tables: &Tables) -> Result<Config, String> {
    let mut config = render_settings(answers, tables)?;
    if answers.folders.projects.is_empty() {
        config.projects.home = folders::projects_home(host, answers).display().to_string();
    }
    Ok(config)
}

/// Says what changed, with the old value where there was one.
fn log_changes(changes: &[Change], now: &Config, log: &Log) {
    for change in changes {
        match change {
            Change::Set { path, .. } => match now.get(path) {
                Some(old) if !old.is_null() => {
                    log.changed(format!("Changed {path} in config.toml (it was {old})"));
                }
                Some(_) | None => log.changed(format!("Changed {path} in config.toml")),
            },
            Change::Reset { path } => log.changed(format!("Reset {path} in config.toml")),
            Change::AddBlock { kind, fields } => {
                let id = fields.get("id").and_then(|v| v.as_str()).unwrap_or("");
                log.changed(format!("Added {kind} {id} to config.toml"));
            }
            Change::RemoveBlock { kind, id } => {
                log.changed(format!("Removed {kind} {id} from config.toml"));
            }
        }
    }
}

/// Makes `config.toml` say what the answers say. Returns true if it wrote.
pub fn write_settings(
    host: &Host,
    answers: &Answers,
    tables: &Tables,
    log: &Log,
) -> Result<bool, String> {
    let path = config_path(host, answers);
    let want = desired(host, answers, tables)?;
    let applied = Applied::load(host)?;
    let wrote = match host.read_text(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let text = render_settings_text(&want)?;
            let wrote = host
                .write_if_different(&path, text.as_bytes())
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if wrote {
                log.changed(format!("Wrote {}", path.display()));
            }
            wrote
        }
        Err(e) => return Err(format!("{}: {e}", path.display())),
        Ok(existing) => {
            let parsed = config::parse(&existing);
            if !parsed.problems.is_empty() {
                let list: Vec<String> = parsed.problems.iter().map(ToString::to_string).collect();
                return Err(format!(
                    "{} has a problem: {}. Correct it or remove the file, then run setup again.",
                    path.display(),
                    list.join("; ")
                ));
            }
            // With no record of the last run, the file itself is the last run.
            let before = applied.settings.clone().unwrap_or(parsed.config.clone());
            let changes = settings_changes(&before, &want);
            let text = config::patch(&existing, &changes).map_err(|problems| {
                let list: Vec<String> = problems.iter().map(ToString::to_string).collect();
                format!("{}: {}", path.display(), list.join("; "))
            })?;
            let wrote = host
                .write_if_different(&path, text.as_bytes())
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if wrote {
                log_changes(&changes, &parsed.config, log);
            }
            wrote
        }
    };
    let mut now = applied;
    now.settings = Some(want);
    now.save(host)?;
    Ok(wrote)
}

/// Makes `personal.toml` hold the look answers. The file is made whole, name
/// included, when it is missing. After that only the keys of the look whose
/// answer changed are touched: the name, and everything the person set in
/// Settings, stay.
pub fn write_personal(host: &Host, answers: &Answers, log: &Log) -> Result<bool, String> {
    let path = personal_path(host, answers);
    let applied = Applied::load(host)?;
    let look = look_of(answers);
    let wrote = match host.read_text(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let text = render_personal_text(answers)?;
            host.write_if_different(&path, text.as_bytes())
                .map_err(|e| format!("{}: {e}", path.display()))?
        }
        Err(e) => return Err(format!("{}: {e}", path.display())),
        Ok(existing) => {
            let before = match applied.look.clone() {
                Some(before) => before,
                None => look_of_file(&existing)?,
            };
            let changes = personal_changes(&before, &look);
            let text = Personal::patch(&existing, &changes).map_err(|problems| {
                let list: Vec<String> = problems.iter().map(ToString::to_string).collect();
                format!("{}: {}", path.display(), list.join("; "))
            })?;
            host.write_if_different(&path, text.as_bytes())
                .map_err(|e| format!("{}: {e}", path.display()))?
        }
    };
    if wrote {
        log.changed("Saved your choices in personal.toml");
    }
    let mut now = applied;
    now.look = Some(look);
    now.save(host)?;
    Ok(wrote)
}

/// The look the file holds, for a run that has no record of the last one.
fn look_of_file(text: &str) -> Result<Look, String> {
    let parsed = Personal::parse(text);
    if !parsed.problems.is_empty() {
        return Err("personal.toml has a problem. Correct it or remove the file.".to_string());
    }
    let personal = parsed.personal;
    let mut answers = Answers::default();
    answers.look.colours = personal.look.colours;
    answers.look.light = personal.look.light.as_str().to_string();
    answers.look.typefaces = personal.look.typefaces.as_str().to_string();
    answers.look.text_size = personal.look.text_size.as_str().to_string();
    Ok(look_of(&answers))
}

/// What `doctor` finds when it sets the settings file against the answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    Missing,
    /// The file cannot be read as settings; the reason names keys, never values.
    Invalid(String),
    Read {
        file: String,
        answers: String,
        /// Keys whose value is not what setup last wrote: the person's own edits.
        by_hand: Vec<String>,
        /// Keys the answers now render differently from what setup last wrote
        /// and the file still holds the old value of: setup has not applied them.
        pending: Vec<String>,
    },
}

fn names(changes: &[Change]) -> Vec<String> {
    let mut out: Vec<String> = changes
        .iter()
        .map(|change| match change {
            Change::Set { path, .. } | Change::Reset { path } => path.clone(),
            Change::AddBlock { kind, fields } => {
                let id = fields.get("id").and_then(|v| v.as_str()).unwrap_or("");
                format!("{kind}.{id}")
            }
            Change::RemoveBlock { kind, id } => format!("{kind}.{id}"),
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Recomputes the fingerprint of the file and of what the answers render, and
/// names every key that differs. The kernel is not part of this version, so the
/// file is what is read; with a kernel it is what the kernel is running.
pub fn compare(host: &Host, answers: &Answers, tables: &Tables) -> Result<Standing, String> {
    let path = config_path(host, answers);
    let existing = match host.read_text(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Standing::Missing),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let parsed = config::parse(&existing);
    if !parsed.problems.is_empty() {
        let list: Vec<String> = parsed.problems.iter().map(ToString::to_string).collect();
        return Ok(Standing::Invalid(list.join("; ")));
    }
    let want = desired(host, answers, tables)?;
    let written = Applied::load(host)?
        .settings
        .unwrap_or(parsed.config.clone());
    let pending = names(&settings_changes(&written, &want))
        .into_iter()
        .filter(|key| names(&settings_changes(&parsed.config, &want)).contains(key))
        .collect();
    let by_hand = names(&settings_changes(&written, &parsed.config));
    Ok(Standing::Read {
        file: config::fingerprint(&parsed.config),
        answers: config::fingerprint(&want),
        by_hand,
        pending,
    })
}
