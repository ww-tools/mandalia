//! Text generated from the definitions: `explain`, the schema for the Settings view and the
//! configuration reference. Nothing here is written twice.

use crate::def::{D, Def, Edit, Kind, Need, Schema, Section, Target, Ty};
use crate::keys::{CONFIG, SCHEMA_VERSION};
use serde_json::{Value as Json, json};

fn ty_json(ty: &Ty) -> Json {
    match ty {
        Ty::Int { min, max } | Ty::Minutes { min, max } => {
            json!({ "kind": ty.name(), "min": min, "max": max })
        }
        Ty::Percent => json!({ "kind": "percent", "min": 0, "max": 100 }),
        Ty::Bool | Ty::Timestamp | Ty::Id | Ty::Secret | Ty::TimeOfDay => {
            json!({ "kind": ty.name() })
        }
        Ty::Text { min, max } => json!({ "kind": "text", "min_length": min, "max_length": max }),
        Ty::OneOf(choices) => json!({ "kind": "one-of", "choices": choices }),
        Ty::Money { max_units } => json!({ "kind": "money", "min": 0, "max": max_units }),
        Ty::List { choices, max_items } => {
            json!({ "kind": "list", "choices": choices, "max_items": max_items })
        }
    }
}

/// A default as the Settings view shows it (money in units, not millionths).
fn default_json(d: &D) -> Json {
    match d {
        D::None => Json::Null,
        D::Bool(b) => json!(b),
        D::Int(n) | D::Money(n) => json!(n),
        D::Text(s) => json!(s),
        D::List(l) => json!(l),
    }
}

fn need_text(need: Need) -> &'static str {
    match need {
        Need::Optional => "optional",
        Need::Required => "required",
        Need::UnlessScripted => "required_unless_scripted",
    }
}

fn def_json(def: &Def, block: Option<&str>) -> Json {
    let (editable, why) = match def.edit {
        Edit::App => (true, Json::Null),
        Edit::FileOnly(r) => (false, json!(r)),
    };
    json!({
        "path": def.path,
        "block": block,
        "label": def.label,
        "help": def.help,
        "type": ty_json(&def.ty),
        "default": default_json(&def.default),
        "need": need_text(def.need),
        "section": def.section.title(),
        "level": def.level.as_str(),
        "needs_restart": def.restart,
        "dangerous": def.dangerous,
        "kind": def.kind.as_str(),
        "editable": editable,
        "file_only_reason": why,
    })
}

/// Every key with every field the Settings view needs. The API serves it.
pub(crate) fn schema_json_of(schema: &Schema) -> Json {
    let mut keys: Vec<Json> = schema.defs.iter().map(|d| def_json(d, None)).collect();
    for block in schema.blocks {
        keys.extend(block.fields.iter().map(|d| def_json(d, Some(block.name))));
    }
    let blocks: Vec<Json> = schema
        .blocks
        .iter()
        .map(|b| json!({ "name": b.name, "form": if b.form == crate::def::Form::Array { "array" } else { "map" }, "fields": b.fields.iter().map(|d| d.path).collect::<Vec<_>>() }))
        .collect();
    let sections: Vec<&str> = Section::ALL.iter().map(|s| s.title()).collect();
    json!({ "schema": SCHEMA_VERSION, "sections": sections, "blocks": blocks, "keys": keys })
}

/// What a type accepts, in words.
fn ty_words(ty: &Ty) -> String {
    match ty {
        Ty::Int { min, max } => format!("a whole number from {min} to {max}"),
        Ty::Percent => "a whole number from 0 to 100".to_string(),
        Ty::Minutes { min, max } => format!("minutes, from {min} to {max}"),
        Ty::Bool => "true or false".to_string(),
        Ty::Text { min, max } => format!("text of {min} to {max} characters"),
        Ty::Id => "a short name (lowercase letters, digits, `-`, `_`)".to_string(),
        Ty::OneOf(c) => format!("one of: {}", c.join(", ")),
        Ty::Money { max_units } => format!("an amount of money from 0 to {max_units}"),
        Ty::Timestamp => "a UTC time like 2027-01-10T00:00:00Z".to_string(),
        Ty::List {
            choices: [],
            max_items,
        } => {
            format!("a list of up to {max_items} short words")
        }
        Ty::List { choices, max_items } => {
            format!("a list of up to {max_items} of: {}", choices.join(", "))
        }
        Ty::Secret => "a reference: `secret:<name>`, `env:<NAME>` or `file:<path>`".to_string(),
        Ty::TimeOfDay => "a time like 22:00, or empty".to_string(),
    }
}

fn default_words(d: &D) -> String {
    match d {
        D::None => "none".to_string(),
        D::Bool(b) => b.to_string(),
        D::Int(n) | D::Money(n) => n.to_string(),
        D::Text("") => "empty".to_string(),
        D::Text(s) => format!("`{s}`"),
        D::List([]) => "empty".to_string(),
        D::List(l) => l.join(", "),
    }
}

fn need_words(need: Need) -> &'static str {
    match need {
        Need::Optional => "",
        Need::Required => "It must be stated.",
        Need::UnlessScripted => "It must be stated, except on the scripted account.",
    }
}

fn def_of_any(schema: &Schema, key: &str) -> Option<&'static Def> {
    match schema.resolve(key)? {
        Target::Scalar(d) | Target::Field { def: d, .. } => Some(d),
    }
}

/// What a key does, in plain words, for `config explain <key>` and the Settings view.
pub(crate) fn explain_in(schema: &Schema, key: &str) -> String {
    let Some(def) = def_of_any(schema, key).or_else(|| schema.find(key)) else {
        let near: Vec<&str> = schema
            .all_defs()
            .map(|d| d.path)
            .filter(|p| p.split('.').next() == key.split('.').next())
            .take(5)
            .collect();
        return if near.is_empty() {
            format!("There is no setting called `{key}`.")
        } else {
            format!(
                "There is no setting called `{key}`. Settings that start the same way: {}.",
                near.join(", ")
            )
        };
    };
    let mut out = format!("{} (`{}`)\n{}\n", def.label, def.path, def.help);
    out.push_str(&format!(
        "Accepts {}. Default: {}.\n",
        ty_words(&def.ty),
        default_words(&def.default)
    ));
    if !need_words(def.need).is_empty() {
        out.push_str(&format!("{}\n", need_words(def.need)));
    }
    out.push_str(&format!(
        "Shown in Settings under {}, {}.\n",
        def.section.title(),
        def.level.as_str()
    ));
    out.push_str(if def.restart {
        "A change needs a restart.\n"
    } else {
        "A change takes effect at once.\n"
    });
    if let Some(consequence) = def.dangerous {
        out.push_str(&format!("Careful: {consequence}\n"));
    }
    if let Edit::FileOnly(why) = def.edit {
        out.push_str(&format!("Only changed by editing the file. {why}\n"));
    }
    out
}

/// What a key of `config.toml` does.
pub fn explain(key: &str) -> String {
    explain_in(&CONFIG, key)
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|")
}

fn reference_row(d: &Def) -> String {
    let mut notes: Vec<String> = Vec::new();
    notes.push(d.level.as_str().to_string());
    if d.kind == Kind::Place {
        notes.push("place".to_string());
    }
    if d.restart {
        notes.push("needs restart".to_string());
    }
    if let Some(c) = d.dangerous {
        notes.push(format!("careful: {c}"));
    }
    if let Edit::FileOnly(why) = d.edit {
        notes.push(format!("file only: {why}"));
    }
    if !need_words(d.need).is_empty() {
        notes.push(need_words(d.need).to_string());
    }
    format!(
        "| `{}` | {} | {} | {} | {} |\n",
        d.path,
        cell(d.help),
        cell(&ty_words(&d.ty)),
        cell(&default_words(&d.default)),
        cell(&notes.join("; "))
    )
}

/// The configuration reference, generated: one table for each section of the Settings view.
pub fn reference_markdown() -> String {
    let mut out = String::from(
        "# Configuration reference\n\nGenerated from the definitions of every key. Do not edit it by hand.\n",
    );
    out.push_str("\nKeys marked place differ from machine to machine and are not part of the settings fingerprint. A block such as `[[forge]]` is written once for each item; its keys are listed with the block's name in front.\n");
    for section in Section::ALL {
        let rows: Vec<String> = CONFIG
            .all_defs()
            .filter(|d| d.section == section)
            .map(reference_row)
            .collect();
        if rows.is_empty() {
            continue;
        }
        out.push_str(&format!("\n## {}\n\n| Key | What it does | Accepts | Default | Notes |\n|---|---|---|---|---|\n", section.title()));
        rows.iter().for_each(|r| out.push_str(r));
    }
    out
}
