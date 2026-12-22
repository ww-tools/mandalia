//! Writing a whole file from typed values, deterministically, for a first write.

use crate::def::{Block, Def, Form, Part, Schema};
use crate::value::{get_path, to_toml};
use serde_json::Value as Json;

fn value_text(def: &Def, v: &Json) -> Option<String> {
    to_toml(def, v).map(|t| t.to_string())
}

fn key_lines(defs: &[&Def], json: &Json, scope: Option<&Json>, out: &mut String) {
    for def in defs {
        let value = match scope {
            Some(element) => element.get(def.key()),
            None => get_path(json, def.path),
        };
        if let Some(text) = value.and_then(|v| value_text(def, v)) {
            out.push_str(&format!("{} = {text}\n", def.key()));
        }
    }
}

fn comment(about: &str, out: &mut String) {
    out.push_str(&format!("# {about}\n"));
}

fn element_header(block: &Block, id: &str) -> String {
    match block.form {
        Form::Array => format!("[[{}]]\n", block.name),
        Form::Map => format!("[{}.{id}]\n", block.name),
    }
}

fn render_block(block: &Block, about: &str, json: &Json, out: &mut String) {
    out.push('\n');
    comment(about, out);
    let mut elements: Vec<(String, &Json)> = match json.get(block.name) {
        Some(Json::Array(items)) => items
            .iter()
            .map(|e| {
                (
                    e.get("id").and_then(Json::as_str).unwrap_or("").to_string(),
                    e,
                )
            })
            .collect(),
        Some(Json::Object(items)) => items.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Some(_) | None => Vec::new(),
    };
    elements.sort_by(|a, b| a.0.cmp(&b.0));
    let fields: Vec<&Def> = block.fields.iter().collect();
    for (id, element) in elements {
        out.push('\n');
        out.push_str(&element_header(block, &id));
        key_lines(&fields, json, Some(element), out);
    }
}

fn render_table(schema: &Schema, table: &str, about: &str, json: &Json, out: &mut String) {
    let defs: Vec<&Def> = schema.defs.iter().filter(|d| d.table() == table).collect();
    let mut body = String::new();
    key_lines(&defs, json, None, &mut body);
    if body.is_empty() {
        return;
    }
    out.push('\n');
    comment(about, out);
    if !table.is_empty() {
        out.push_str(&format!("[{table}]\n"));
    }
    out.push_str(&body);
}

/// A whole file from stored values: the tables and blocks in the order of the layout, blocks
/// sorted by id, each section with a short comment taken from the definitions.
pub(crate) fn render_json(schema: &Schema, json: &Json) -> String {
    let mut out = String::new();
    for part in schema.layout {
        match part {
            Part::Table(table, about) => render_table(schema, table, about, json, &mut out),
            Part::Block(name, about) => {
                if let Some(block) = schema.block(name) {
                    render_block(block, about, json, &mut out);
                }
            }
        }
    }
    out.trim_start_matches('\n').to_string()
}
