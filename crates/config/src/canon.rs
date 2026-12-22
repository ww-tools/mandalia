//! The canonical form of the settings and its fingerprint (A27).
//!
//! Only `Settings` keys are in it. A `Place` key never is, and a key of `personal.toml` is not
//! even reachable from here. The form is one line for each key in the order of the definitions,
//! and the blocks after the plain keys, each block's lines together, blocks sorted by id.

use crate::def::{Form, Kind};
use crate::keys::CONFIG;
use crate::model::Config;
use crate::value::get_path;
use serde_json::Value as Json;
use sha2::{Digest, Sha256};

fn line(path: &str, value: Option<&Json>) -> String {
    format!(
        "{path}={}\n",
        value.map_or_else(|| "null".to_string(), Json::to_string)
    )
}

fn group(block: &crate::def::Block, id: &str, element: &Json) -> String {
    let mut out = String::new();
    for def in block.fields.iter().filter(|d| d.kind == Kind::Settings) {
        out.push_str(&line(
            &format!("{}[{id}].{}", block.name, def.key()),
            element.get(def.key()),
        ));
    }
    out
}

fn sorted_list(value: Option<&Json>) -> Option<Json> {
    let Json::Array(items) = value? else {
        return value.cloned();
    };
    let mut items = items.clone();
    items.sort_by_key(Json::to_string);
    Some(Json::Array(items))
}

/// The settings in one fixed form: the same settings give the same text, in any order of lists.
pub fn canonical_settings(config: &Config) -> String {
    let json = config.to_json();
    let mut out = String::new();
    for def in CONFIG.defs.iter().filter(|d| d.kind == Kind::Settings) {
        let value = sorted_list(get_path(&json, def.path));
        out.push_str(&line(def.path, value.as_ref()));
    }
    for block in CONFIG.blocks {
        let mut groups: Vec<(String, String)> = Vec::new();
        match (block.form, json.get(block.name)) {
            (Form::Array, Some(Json::Array(items))) => {
                for item in items {
                    let id = item.get("id").and_then(Json::as_str).unwrap_or("");
                    groups.push((id.to_string(), group(block, id, item)));
                }
            }
            (Form::Map, Some(Json::Object(items))) => {
                for (id, item) in items {
                    groups.push((id.clone(), group(block, id, item)));
                }
            }
            (Form::Array | Form::Map, _) => {}
        }
        groups.sort();
        for (_, text) in groups {
            out.push_str(&text);
        }
    }
    out
}

/// The SHA-256 of the canonical settings, in hex.
pub fn fingerprint(config: &Config) -> String {
    use std::fmt::Write as _;
    let digest = Sha256::digest(canonical_settings(config).as_bytes());
    digest
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            // Writing to a String cannot fail.
            let _ = write!(out, "{byte:02x}");
            out
        })
}
