//! The one definition of every configuration key (L24, A22, A27, B37).
//!
//! `keys.rs` defines each key once: its words, type and range, default, section, level, whether it
//! needs a restart, whether it is dangerous, its kind and whether the app can edit it. Everything
//! else is made from that table: the parser, environment overrides, the canonical settings and
//! their fingerprint, rendering and patching, `explain`, the schema the Settings view is drawn
//! from, and the configuration reference. `model.rs` holds the typed `Config`; a test keeps it
//! and the table equal.
//!
//! The crate reads no file, no clock and no environment: callers pass text and pairs.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod canon;
mod def;
mod docs;
mod env;
mod keys;
mod model;
mod parse;
mod patch;
mod personal;
mod policy;
mod render;
mod value;

pub use canon::{canonical_settings, fingerprint};
pub use def::{Block, D, Def, Edit, Form, Kind, Level, Need, Section, Ty};
pub use docs::{explain, reference_markdown};
pub use env::{Locked, Overridden, apply_env, variable_name};
pub use keys::{BLOCKS, KEYS, SCHEMA_VERSION, place_keys};
pub use model::*;
pub use parse::{Issue, Parsed, Problem, Warning, cross_check, def_of, parse};
pub use patch::Change;
pub use personal::{PERSONAL_KEYS, ParsedPersonal, Personal};
pub use policy::{CONSTANTS, MAPPED, live_policy, policy_of};

use serde_json::Value;

/// A whole `config.toml`, deterministically, for a first write. Blocks are sorted by id.
pub fn render(config: &Config) -> String {
    render::render_json(&keys::CONFIG, &config.to_json())
}

/// Apply only the changed keys to the current text, keeping its comments and key order, and
/// validate the whole result. Either the new text, or every problem against its key; nothing is
/// half applied.
pub fn patch(current_text: &str, changes: &[Change]) -> Result<String, Vec<Problem>> {
    let text = patch::apply_changes(&keys::CONFIG, current_text, changes)?;
    let parsed = parse(&text);
    if parsed.problems.is_empty() {
        Ok(text)
    } else {
        Err(parsed.problems)
    }
}

/// Every key with every field the Settings view needs. The API serves it.
pub fn schema_json() -> Value {
    docs::schema_json_of(&keys::CONFIG)
}
