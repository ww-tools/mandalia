//! The settings and the personal file. The engine never reads the personal one, and it is in
//! no fingerprint.

use crate::auth::write_private;
use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::{newest_first, page};
use crate::settings::{self, Effective, Version};
use crate::types::*;
use crate::views::time;
use config::{Change, Personal};
use serde_json::{Map, Value};

pub(crate) const PERSONAL_FILE: &str = "personal.toml";

fn values(version: u64, effective: &Effective) -> ConfigValues {
    ConfigValues {
        version,
        values: settings::values_of(effective),
        locked: effective.locked.clone(),
        fingerprint: config::fingerprint(&effective.config),
    }
}

fn saved(app: &App, restart_needed: Vec<String>) -> Result<Answer, ApiError> {
    let (version, effective) = app.settings.look(&app.engine, app.now())?;
    let ConfigValues {
        version,
        values,
        locked,
        fingerprint,
    } = values(version, &effective);
    Answer::json(&ConfigSaved {
        version,
        values,
        locked,
        fingerprint,
        restart_needed,
    })
}

pub fn schema(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    let (_, effective) = app.settings.look(&app.engine, app.now())?;
    Answer::json(&crate::schema::of(&effective.config))
}

pub fn get(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    let (version, effective) = app.settings.look(&app.engine, app.now())?;
    Answer::json(&values(version, &effective))
}

pub fn patch(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let body: ConfigPatchBody = call.json()?;
    let restart = app
        .settings
        .save(&app.engine, Some(body.version), &body.changes, app.now())?;
    app.wake();
    saved(app, restart)
}

fn entry((v, current): (Version, bool)) -> HistoryEntry {
    HistoryEntry {
        version: v.version,
        at: time(v.at),
        who: v.who,
        summary: v.summary,
        changes: v
            .changes
            .into_iter()
            .map(|d| HistoryChange {
                key: d.key,
                label: d.label,
                from: d.from,
                to: d.to,
            })
            .collect(),
        current,
    }
}

pub fn history(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let items = app
        .settings
        .versions(&app.engine, app.now())?
        .into_iter()
        .map(|v| (newest_first(v.0.version), entry(v)))
        .collect();
    page(call, items)
}

pub(crate) fn restore(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let version: u64 = call
        .param("version")
        .parse()
        .map_err(|_| ApiError::not_found("There is no such earlier version."))?;
    call.concerns("version", version);
    let restart = app.settings.restore(&app.engine, version, app.now())?;
    app.wake();
    saved(app, restart)
}

fn personal_text(app: &App) -> Result<String, ApiError> {
    settings::read_file(&app.config.root.join(PERSONAL_FILE))
        .map_err(|_| ApiError::server("Your own choices could not be read."))
}

/// The personal file as the app reads it, without its layout number.
fn shown(text: &str) -> Result<Answer, ApiError> {
    let parsed = Personal::parse(text);
    let mut value = serde_json::to_value(parsed.personal)
        .map_err(|_| ApiError::server("Your own choices could not be written out."))?;
    if let Some(map) = value.as_object_mut() {
        map.remove("schema");
    }
    Ok(Answer::Json(value))
}

pub fn personal(app: &App, _: &mut Call) -> Result<Answer, ApiError> {
    shown(&personal_text(app)?)
}

fn personal_changes(body: PersonalPatchBody) -> Result<Vec<Change>, ApiError> {
    let parts: [(&str, Option<Value>); 6] = [
        ("you", body.you),
        ("look", body.look),
        ("notice", body.notice),
        ("activity", body.activity),
        ("home", body.home),
        ("formats", body.formats),
    ];
    let mut changes = Vec::new();
    for (table, value) in parts {
        let Some(value) = value else {
            continue;
        };
        let keys: Map<String, Value> = match value {
            Value::Object(keys) => keys,
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_) => return Err(crate::dispatch::unreadable()),
        };
        changes.extend(keys.into_iter().map(|(key, value)| Change::Set {
            path: format!("{table}.{key}"),
            value,
        }));
    }
    Ok(changes)
}

pub(crate) fn patch_personal(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let changes = personal_changes(call.json()?)?;
    let _held = app.files();
    let mut text = personal_text(app)?;
    if text.is_empty() {
        text = Personal::defaults().render();
    }
    let next = Personal::patch(&text, &changes).map_err(|problems| {
        let list: Vec<(String, String)> =
            problems.into_iter().map(|p| (p.path, p.message)).collect();
        ApiError::invalid(&list)
    })?;
    write_private(&app.config.root.join(PERSONAL_FILE), next.as_bytes())
        .map_err(|_| ApiError::server("Your own choices could not be saved."))?;
    shown(&next)
}
