//! The one schema of the settings, made from the config crate's own definitions: the sections
//! and, for each key of the file and each personal key, what the app needs to draw it.

use crate::settings;
use crate::types::{Consequence, FieldInfo, Reason, SchemaView, SectionInfo};
use config::{Block, Config, D, Def, Edit, Level, Section, Ty};
use serde_json::{Value, json};

fn section_id(section: Section) -> &'static str {
    match section {
        Section::General => "general",
        Section::Folders => "folders",
        Section::AiProvider => "ai_provider",
        Section::Agents => "agents",
        Section::CodeHost => "code_host",
        Section::Spending => "spending",
        Section::Automation => "automation",
        Section::Workers => "workers",
        Section::Look => "look",
        Section::Modules => "modules",
        Section::Backups => "backups",
    }
}

fn section_help(section: Section) -> &'static str {
    match section {
        Section::General => "The name of this installation and where it answers.",
        Section::Folders => "Where new projects go and where each project is.",
        Section::AiProvider => "The accounts that do the work.",
        Section::Agents => "Which account and model work at each effort.",
        Section::CodeHost => "Where your projects are hosted.",
        Section::Spending => "What is kept for you and what a job may cost.",
        Section::Automation => "What happens without asking you.",
        Section::Workers => "How much runs at once, and where.",
        Section::Look => "How the window looks and greets you.",
        Section::Modules => "Extra parts that can be switched on.",
        Section::Backups => "How often a copy is made and how long records stay.",
    }
}

/// A value of a list of choices in words: `api_key` is shown as `Api key`.
fn words(id: &str) -> String {
    let spaced = id.replace(['-', '_'], " ");
    let mut letters = spaced.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn choices(all: &[&str]) -> Value {
    Value::Array(
        all.iter()
            .map(|c| json!({ "id": c, "label": words(c) }))
            .collect(),
    )
}

/// Keys that name a folder on this computer.
const FOLDERS: &[&str] = &["projects.home", "project.path", "instance.data_dir"];

fn kind(def: &Def) -> Value {
    if FOLDERS.contains(&def.path) {
        return json!({ "kind": "folder" });
    }
    let int = |min: i64, max: i64, unit: Option<&str>| json!({ "kind": "int", "min": min, "max": max, "unit": unit });
    match def.ty {
        Ty::Int { min, max } => int(min, max, None),
        Ty::Percent => int(0, 100, Some("percent")),
        Ty::Minutes { min, max } => int(min, max, Some("minutes")),
        Ty::Money { max_units } => {
            json!({ "kind": "number", "min": 0, "max": max_units, "unit": null })
        }
        Ty::Bool => json!({ "kind": "bool" }),
        Ty::Text { max, .. } => json!({ "kind": "text", "max_length": max, "pattern": null }),
        Ty::Id => json!({ "kind": "text", "max_length": 32, "pattern": null }),
        Ty::Timestamp => json!({ "kind": "text", "max_length": 20, "pattern": null }),
        Ty::OneOf(all) => json!({ "kind": "choice", "choices": choices(all) }),
        Ty::List { choices: [], .. } => {
            json!({ "kind": "list", "item": "text", "choices": null })
        }
        Ty::List { choices: all, .. } => {
            json!({ "kind": "list", "item": "choice", "choices": choices(all) })
        }
        Ty::Secret => json!({ "kind": "secret_ref", "secret_kind": def.key() }),
        Ty::TimeOfDay => json!({ "kind": "time", "format": "hh:mm" }),
    }
}

fn default_value(def: &Def, value: D) -> Value {
    match value {
        D::Money(units) if matches!(def.ty, Ty::Money { .. }) => Value::from(units),
        D::None | D::Bool(_) | D::Int(_) | D::Money(_) | D::Text(_) | D::List(_) => {
            value.to_json().unwrap_or(Value::Null)
        }
    }
}

fn field(key: String, file: &str, def: &Def, default: D) -> FieldInfo {
    FieldInfo {
        key,
        section: section_id(def.section).to_string(),
        file: file.to_string(),
        label: def.label.to_string(),
        help: def.help.to_string(),
        r#type: kind(def),
        default: default_value(def, default),
        level: def.level.as_str().to_string(),
        needs_restart: def.restart,
        dangerous: def.dangerous.map(|c| Consequence {
            consequence: c.to_string(),
        }),
        file_only: match def.edit {
            Edit::FileOnly(why) => Some(Reason {
                reason: why.to_string(),
            }),
            Edit::App => None,
        },
        readable: !matches!(def.ty, Ty::Secret),
    }
}

fn block_fields(out: &mut Vec<FieldInfo>, block: &Block, config: &Config) {
    let values = settings::flatten(config);
    let prefix = format!("{}.", block.name);
    let mut ids: Vec<&str> = values
        .keys()
        .filter_map(|k| k.strip_prefix(&prefix)?.split_once('.').map(|(id, _)| id))
        .collect();
    ids.dedup();
    for id in ids {
        let seed = block.seed.iter().find(|s| s.id == id);
        for def in block.fields.iter().filter(|d| d.key() != "id") {
            let default = seed
                .and_then(|s| s.set.iter().find(|(k, _)| *k == def.key()))
                .map_or(def.default, |(_, v)| *v);
            let key = format!("{}.{id}.{}", block.name, def.key());
            out.push(field(key, "config", def, default));
        }
    }
}

/// The schema for the settings as they are: a repeated block has a field for each one there
/// is.
pub fn of(config: &Config) -> SchemaView {
    let mut fields: Vec<FieldInfo> = config::KEYS
        .iter()
        .map(|d| field(d.path.to_string(), "config", d, d.default))
        .collect();
    for block in config::BLOCKS {
        block_fields(&mut fields, block, config);
    }
    // The personal file's layout number is its own business.
    fields.extend(
        config::PERSONAL_KEYS
            .iter()
            .filter(|d| d.path != "schema")
            .map(|d| field(d.path.to_string(), "personal", d, d.default)),
    );
    let sections = Section::ALL
        .into_iter()
        .map(|s| {
            let id = section_id(s);
            let simple = fields
                .iter()
                .any(|f| f.section == id && f.level == Level::Simple.as_str());
            SectionInfo {
                id: id.to_string(),
                label: s.title().to_string(),
                help: section_help(s).to_string(),
                level: if simple {
                    Level::Simple
                } else {
                    Level::Advanced
                }
                .as_str()
                .to_string(),
            }
        })
        .collect();
    SchemaView {
        schema_version: u64::try_from(config::SCHEMA_VERSION).unwrap_or(0),
        sections,
        fields,
    }
}
