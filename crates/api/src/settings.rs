//! The configuration file as the interface sees it: what is in it, what runs, its history of
//! the last versions, and the one way it is saved (`config::patch`, so comments and order
//! stay). A secret is never a setting: settings hold references only, and a reference is not
//! shown.
//!
//! The file is the source of truth. A change made by hand is noticed by its digest, gets a
//! version of its own (so a save that started from the older one is refused) and, when it is
//! sound, reaches the engine like any other change.

use crate::auth::write_private;
use crate::error::ApiError;
use config::{Change, Config, Def, Ty};
use domain::command::Reply;
use domain::names;
use domain::time::Time;
use domain::types::sha256_hex;
use engine::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub(crate) const CONFIG_FILE: &str = "config.toml";
const HISTORY_DIR: &str = "config-history";
const INDEX_FILE: &str = "index.json";
/// Versions of the file that are kept (spec 11 section 5).
pub(crate) const KEPT: usize = 20;

/// Every problem against its key.
pub type Problems = Vec<(String, String)>;

/// The settings a text asks for, with the environment on top.
#[derive(Clone, Debug)]
pub struct Effective {
    pub config: Config,
    /// Keys the environment decided, with the reason.
    pub locked: BTreeMap<String, String>,
}

fn as_problems(issues: Vec<config::Problem>) -> Problems {
    issues.into_iter().map(|i| (i.path, i.message)).collect()
}

/// Reads and checks a whole file as the kernel would run it.
pub fn effective(text: &str, env: &[(String, String)]) -> Result<Effective, Problems> {
    let parsed = config::parse(text);
    if !parsed.problems.is_empty() {
        return Err(as_problems(parsed.problems));
    }
    let over = config::apply_env(&parsed.config, env);
    if !over.problems.is_empty() {
        return Err(as_problems(over.problems));
    }
    config::policy_of(&over.config).map_err(as_problems)?;
    Ok(Effective {
        config: over.config,
        locked: over
            .locked
            .into_iter()
            .map(|l| (l.path, l.reason))
            .collect(),
    })
}

/// The definition behind a key as the app writes it (`profiles.small.model`).
pub(crate) fn def_for(key: &str) -> Option<&'static Def> {
    if let Some(def) = config::KEYS.iter().find(|d| d.path == key) {
        return Some(def);
    }
    let mut parts = key.split('.');
    let (name, _, field) = (parts.next()?, parts.next()?, parts.next()?);
    let block = config::BLOCKS.iter().find(|b| b.name == name)?;
    block.field(field).filter(|_| parts.next().is_none())
}

pub(crate) fn label_for(key: &str) -> String {
    def_for(key).map_or_else(|| "the settings file".to_string(), |d| d.label.to_string())
}

/// Money is kept in millionths and written in whole units.
pub(crate) fn units(micros: i64) -> Value {
    if micros % 1_000_000 == 0 {
        Value::from(micros / 1_000_000)
    } else {
        Value::from(micros as f64 / 1_000_000.0)
    }
}

fn shown_value(def: &Def, value: Option<&Value>) -> Value {
    match (def.ty, value) {
        (Ty::Secret, _) | (_, None) => Value::Null,
        (Ty::Money { .. }, Some(v)) => v.as_i64().map_or(Value::Null, units),
        (_, Some(v)) => v.clone(),
    }
}

fn leaf<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |v, part| v.get(part))
}

fn element_values(out: &mut BTreeMap<String, Value>, block: &config::Block, id: &str, v: &Value) {
    for def in block.fields.iter().filter(|d| d.key() != "id") {
        out.insert(
            format!("{}.{id}.{}", block.name, def.key()),
            shown_value(def, v.get(def.key())),
        );
    }
}

/// Every key with its value, in the form the app reads. A reference to a credential is null.
pub fn flatten(config: &Config) -> BTreeMap<String, Value> {
    let json = serde_json::to_value(config).unwrap_or(Value::Null);
    let mut out = BTreeMap::new();
    for def in config::KEYS {
        out.insert(
            def.path.to_string(),
            shown_value(def, leaf(&json, def.path)),
        );
    }
    for block in config::BLOCKS {
        match json.get(block.name) {
            Some(Value::Array(items)) => {
                for item in items {
                    let id = item.get("id").and_then(Value::as_str).unwrap_or("");
                    element_values(&mut out, block, id, item);
                }
            }
            Some(Value::Object(items)) => {
                for (id, item) in items {
                    element_values(&mut out, block, id, item);
                }
            }
            Some(Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)) | None => {}
        }
    }
    out
}

/// One key that differs between two configurations.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Difference {
    pub key: String,
    pub label: String,
    pub from: Value,
    pub to: Value,
}

/// What differs, the references to credentials included (they are shown as null on both sides).
pub(crate) fn differences(before: &Config, after: &Config) -> Vec<Difference> {
    let (old, new) = (flatten(before), flatten(after));
    let refs = |c: &Config| serde_json::to_value(c).unwrap_or(Value::Null);
    let (old_raw, new_raw) = (refs(before), refs(after));
    let mut keys: Vec<&String> = old.keys().chain(new.keys()).collect();
    keys.sort();
    keys.dedup();
    let changed_reference = |key: &str| {
        matches!(def_for(key).map(|d| d.ty), Some(Ty::Secret))
            && reference_at(&old_raw, key) != reference_at(&new_raw, key)
    };
    keys.into_iter()
        .filter(|k| old.get(*k) != new.get(*k) || changed_reference(k))
        .map(|k| Difference {
            key: k.clone(),
            label: label_for(k),
            from: old.get(k).cloned().unwrap_or(Value::Null),
            to: new.get(k).cloned().unwrap_or(Value::Null),
        })
        .collect()
}

fn reference_at(raw: &Value, key: &str) -> Option<String> {
    let mut parts = key.split('.');
    let (name, id, field) = (parts.next()?, parts.next()?, parts.next()?);
    let element = raw
        .get(name)?
        .as_array()?
        .iter()
        .find(|e| e.get("id").and_then(Value::as_str) == Some(id))?;
    element.get(field)?.as_str().map(str::to_string)
}

/// Every reference to a credential the settings hold, with its key.
pub(crate) fn references(config: &Config) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for a in &config.runtime_account {
        if let Some(r) = &a.api_key {
            out.push((format!("runtime_account.{}.api_key", a.id), r.clone()));
        }
    }
    for f in &config.forge {
        if let Some(r) = &f.token {
            out.push((format!("forge.{}.token", f.id), r.clone()));
        }
    }
    out
}

/// One version of the file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    pub version: u64,
    pub at: Time,
    pub who: String,
    pub summary: String,
    pub digest: String,
    /// The text is kept only when it is sound, so that nothing written by mistake is copied.
    pub kept: bool,
    pub changes: Vec<Difference>,
}

/// The files of the history, oldest first.
#[derive(Clone)]
struct History {
    dir: PathBuf,
}

impl History {
    fn list(&self) -> std::io::Result<Vec<Version>> {
        match std::fs::read(self.dir.join(INDEX_FILE)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| std::io::Error::other("the history of the settings cannot be read")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    fn file(&self, version: u64) -> PathBuf {
        self.dir.join(format!("{version}.toml"))
    }

    fn text(&self, version: u64) -> std::io::Result<String> {
        std::fs::read_to_string(self.file(version))
    }

    /// The newest kept text that is sound, for the differences of the next version.
    fn newest_kept(&self, list: &[Version]) -> Option<String> {
        list.iter()
            .rev()
            .find(|v| v.kept)
            .and_then(|v| self.text(v.version).ok())
    }

    fn push(
        &self,
        text: &str,
        sound: bool,
        who: &str,
        summary: &str,
        at: Time,
    ) -> std::io::Result<u64> {
        std::fs::create_dir_all(&self.dir)?;
        let mut list = self.list()?;
        let version = list.last().map_or(1, |v| v.version + 1);
        let changes = match self.newest_kept(&list) {
            Some(before) if sound => {
                differences(&config::parse(&before).config, &config::parse(text).config)
            }
            Some(_) | None => Vec::new(),
        };
        if sound {
            write_private(&self.file(version), text.as_bytes())?;
        }
        list.push(Version {
            version,
            at,
            who: who.to_string(),
            summary: summary.to_string(),
            digest: sha256_hex(text.as_bytes()),
            kept: sound,
            changes,
        });
        while list.len() > KEPT {
            let old = list.remove(0);
            if old.kept {
                std::fs::remove_file(self.file(old.version))?;
            }
        }
        write_private(&self.dir.join(INDEX_FILE), &serde_json::to_vec(&list)?)?;
        Ok(version)
    }
}

/// What the program runs with.
pub struct Live {
    /// The settings the program started with; a key that needs a restart still has this value.
    pub started: Config,
    /// The text read at the start, which is the last known good one once the start is ready.
    pub started_text: String,
    /// The newest sound settings, which the engine was given.
    pub running: Effective,
}

pub struct Settings {
    root: PathBuf,
    env: Vec<(String, String)>,
    history: History,
    live: Mutex<Live>,
}

/// The file as it is now.
pub(crate) struct Now {
    pub text: String,
    pub version: u64,
}

fn unsaved(_: std::io::Error) -> ApiError {
    ApiError::server("The settings could not be read or saved.")
}

pub fn read_file(path: &Path) -> std::io::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

impl Settings {
    /// Reads the file the program starts with. An unsound file is refused: the caller decides
    /// before this what to start with (`prepare_start`).
    pub fn open(root: &Path, env: &[(String, String)], at: Time) -> Result<Settings, Problems> {
        let io = |_: std::io::Error| {
            vec![(
                String::new(),
                "The settings file could not be read.".to_string(),
            )]
        };
        let text = read_file(&root.join(CONFIG_FILE)).map_err(io)?;
        let running = effective(&text, env)?;
        let settings = Settings {
            root: root.to_path_buf(),
            env: env.to_vec(),
            history: History {
                dir: root.join(HISTORY_DIR),
            },
            live: Mutex::new(Live {
                started: running.config.clone(),
                started_text: text.clone(),
                running,
            }),
        };
        let list = settings.history.list().map_err(io)?;
        if list.last().map(|v| v.digest.clone()) != Some(sha256_hex(text.as_bytes())) {
            let summary = "The settings as they were at a start.";
            settings
                .history
                .push(&text, true, names::PRODUCT, summary, at)
                .map_err(io)?;
        }
        Ok(settings)
    }

    pub fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn path(&self) -> PathBuf {
        self.root.join(CONFIG_FILE)
    }

    /// Looks at the file: a change made outside gets a version and, when sound, is run.
    fn sync(&self, live: &mut Live, engine: &Engine, at: Time) -> Result<Now, ApiError> {
        let text = read_file(&self.path()).map_err(unsaved)?;
        let list = self.history.list().map_err(unsaved)?;
        if let Some(last) = list.last()
            && last.digest == sha256_hex(text.as_bytes())
        {
            return Ok(Now {
                text,
                version: last.version,
            });
        }
        let read = effective(&text, &self.env);
        let summary = "Changed outside this window.";
        let sound = read.is_ok();
        // Run before it is recorded, so that a failure here is tried again.
        if let Ok(read) = read {
            engine.reload_settings(&read.config)?;
            live.running = read;
        }
        let version = self
            .history
            .push(&text, sound, names::PRODUCT, summary, at)
            .map_err(unsaved)?;
        Ok(Now { text, version })
    }

    /// The version of the file and what runs.
    pub fn look(&self, engine: &Engine, at: Time) -> Result<(u64, Effective), ApiError> {
        let mut live = self.live();
        let now = self.sync(&mut live, engine, at)?;
        Ok((now.version, live.running.clone()))
    }

    /// Writes a sound text, records it and gives it to the engine. When the engine does not
    /// take it, the file is put back.
    fn commit(
        &self,
        live: &mut Live,
        engine: &Engine,
        before: &str,
        text: &str,
        summary: &str,
        at: Time,
    ) -> Result<Vec<String>, ApiError> {
        let next = effective(text, &self.env).map_err(|p| ApiError::invalid(&p))?;
        let restart = differences(&live.running.config, &next.config)
            .into_iter()
            .filter(|d| def_for(&d.key).is_some_and(|def| def.restart))
            .map(|d| d.key)
            .collect();
        write_private(&self.path(), text.as_bytes()).map_err(unsaved)?;
        let refused = match engine.reload_settings(&next.config) {
            Ok(Reply::Refused(refusal)) => Some(ApiError::from(&refusal)),
            Ok(_) => None,
            Err(e) => Some(ApiError::from(e)),
        };
        if let Some(error) = refused {
            write_private(&self.path(), before.as_bytes()).map_err(unsaved)?;
            return Err(error);
        }
        self.history
            .push(text, true, "you", summary, at)
            .map_err(unsaved)?;
        live.running = next;
        crate::start::forget_undone(&self.root).map_err(unsaved)?;
        Ok(restart)
    }

    /// Saves what changed, from the version the person started with. `changes` maps a key to
    /// its new value; null takes the key out of the file. Returns the keys that wait for a
    /// restart.
    pub fn save(
        &self,
        engine: &Engine,
        version: Option<u64>,
        changes: &BTreeMap<String, Value>,
        at: Time,
    ) -> Result<Vec<String>, ApiError> {
        let mut live = self.live();
        let now = self.sync(&mut live, engine, at)?;
        if version.is_some_and(|v| v != now.version) {
            return Err(ApiError::new(
                409,
                "config_changed",
                "The settings changed after you opened them. Load them again.",
            ));
        }
        let mut problems = Problems::new();
        let mut wanted = Vec::new();
        for (key, value) in changes {
            if let Some(reason) = live.running.locked.get(key) {
                problems.push((key.clone(), reason.clone()));
            } else if unknown_effort(&live.running.config, key) {
                problems.push((key.clone(), "There is no effort by that name.".to_string()));
            } else if value.is_null() {
                wanted.push(Change::Reset { path: key.clone() });
            } else {
                wanted.push(Change::Set {
                    path: key.clone(),
                    value: value.clone(),
                });
            }
        }
        let patched = config::patch(&now.text, &wanted)
            .and_then(|text| config::policy_of(&config::parse(&text).config).map(|_| text));
        match patched {
            Err(found) => problems.extend(as_problems(found)),
            Ok(text) if problems.is_empty() => {
                if text == now.text {
                    return Ok(Vec::new());
                }
                let summary = summary_of(changes);
                return self.commit(&mut live, engine, &now.text, &text, &summary, at);
            }
            Ok(_) => {}
        }
        Err(ApiError::invalid(&problems))
    }

    /// Adds or changes whole blocks of the file, as setup does for an account.
    pub(crate) fn change(
        &self,
        engine: &Engine,
        changes: &[Change],
        summary: &str,
        at: Time,
    ) -> Result<(), ApiError> {
        let mut live = self.live();
        let now = self.sync(&mut live, engine, at)?;
        let text = config::patch(&now.text, changes)
            .and_then(|text| config::policy_of(&config::parse(&text).config).map(|_| text))
            .map_err(|found| ApiError::invalid(&as_problems(found)))?;
        if text != now.text {
            self.commit(&mut live, engine, &now.text, &text, summary, at)?;
        }
        Ok(())
    }

    /// The versions, newest first, with whether each is the one in the file.
    pub(crate) fn versions(
        &self,
        engine: &Engine,
        at: Time,
    ) -> Result<Vec<(Version, bool)>, ApiError> {
        let current = self.look(engine, at)?.0;
        let mut list = self.history.list().map_err(unsaved)?;
        list.reverse();
        Ok(list
            .into_iter()
            .map(|v| {
                let is_current = v.version == current;
                (v, is_current)
            })
            .collect())
    }

    /// Puts an earlier version of the whole file back.
    pub(crate) fn restore(
        &self,
        engine: &Engine,
        version: u64,
        at: Time,
    ) -> Result<Vec<String>, ApiError> {
        let mut live = self.live();
        let now = self.sync(&mut live, engine, at)?;
        let list = self.history.list().map_err(unsaved)?;
        let missing = || ApiError::not_found("There is no such earlier version.");
        list.iter()
            .find(|v| v.version == version && v.kept)
            .ok_or_else(missing)?;
        let text = self.history.text(version).map_err(|_| missing())?;
        let then = effective(&text, &self.env).map_err(|p| ApiError::invalid(&p))?;
        let fixed: Problems = differences(&live.running.config, &then.config)
            .into_iter()
            .filter_map(|d| match def_for(&d.key)?.edit {
                config::Edit::FileOnly(why) => Some((d.key, why.to_string())),
                config::Edit::App => None,
            })
            .collect();
        if !fixed.is_empty() {
            return Err(ApiError::invalid(&fixed));
        }
        if text == now.text {
            return Ok(Vec::new());
        }
        let summary = format!("Went back to version {version}.");
        self.commit(&mut live, engine, &now.text, &text, &summary, at)
    }

    /// Keys whose new value waits for a restart.
    pub(crate) fn waiting_for_restart(&self) -> Vec<String> {
        let live = self.live();
        differences(&live.started, &live.running.config)
            .into_iter()
            .filter(|d| def_for(&d.key).is_some_and(|def| def.restart))
            .map(|d| d.key)
            .collect()
    }
}

/// An effort the file does not have would be made by writing one of its keys.
fn unknown_effort(config: &Config, key: &str) -> bool {
    key.strip_prefix("profiles.")
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(name, _)| !config.profiles.contains_key(name))
}

fn summary_of(changes: &BTreeMap<String, Value>) -> String {
    let names: Vec<String> = changes.keys().take(3).map(|k| label_for(k)).collect();
    let more = if changes.len() > 3 { " and others" } else { "" };
    format!("Changed {}{more}.", names.join(", "))
}

/// The values in the form `GET /config` gives.
pub(crate) fn values_of(effective: &Effective) -> Map<String, Value> {
    flatten(&effective.config).into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_keyed_as_the_app_writes_them_and_references_are_not_shown() {
        let text =
            "[[forge]]\nid = \"own\"\nkind = \"local\"\ntoken = \"secret:forge.own.token\"\n";
        let config = effective(text, &[]).unwrap().config;
        let all = flatten(&config);
        assert_eq!(all["forge.own.token"], Value::Null);
        assert_eq!(all["budget.weekly_floor"], Value::from(100));
        assert_eq!(all["profiles.small.model"], Value::from("scripted"));
        assert_eq!(
            references(&config),
            vec![(
                "forge.own.token".to_string(),
                "secret:forge.own.token".to_string()
            )]
        );
        for key in all.keys() {
            assert!(def_for(key).is_some(), "{key}");
        }
    }

    #[test]
    fn a_changed_reference_counts_as_a_difference() {
        let at = |name: &str| {
            let text =
                format!("[[forge]]\nid = \"own\"\nkind = \"local\"\ntoken = \"secret:{name}\"\n");
            effective(&text, &[]).unwrap().config
        };
        let found = differences(&at("forge.own.token"), &at("forge.own.other"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].key, "forge.own.token");
        assert_eq!((&found[0].from, &found[0].to), (&Value::Null, &Value::Null));
    }
}
