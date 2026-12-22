//! `mandalia config check` and `mandalia config show`: the settings file as the engine would
//! read it, without a running kernel. No value of a key is ever printed.

use crate::failure::{FAILED, Failure};
use crate::output::out;
use crate::serve::own_variables;
use config::{Config, Issue};
use serde_json::Value;
use std::path::Path;

/// The file read with the environment on top, and every problem and warning of it.
struct Checked {
    config: Config,
    problems: Vec<Issue>,
    warnings: Vec<Issue>,
}

fn check_text(text: &str, env: &[(String, String)]) -> Checked {
    let parsed = config::parse(text);
    let mut checked = Checked {
        config: parsed.config,
        problems: parsed.problems,
        warnings: parsed.warnings,
    };
    if !checked.problems.is_empty() {
        return checked;
    }
    let over = config::apply_env(&checked.config, env);
    checked.problems = over.problems;
    checked.warnings.extend(over.warnings);
    checked.config = over.config;
    if checked.problems.is_empty()
        && let Err(problems) = config::policy_of(&checked.config)
    {
        checked.problems = problems;
    }
    checked
}

/// The settings of a file with the environment on top, when nothing is wrong with them.
pub(crate) fn effective(file: &Path) -> Result<Config, Failure> {
    from_text(&read(file)?)
}

fn from_text(text: &str) -> Result<Config, Failure> {
    let checked = check_text(text, &own_variables());
    match checked.problems.first() {
        None => Ok(checked.config),
        Some(problem) => Err(Failure::refused(line("Problem", problem))),
    }
}

/// Like [`effective`], where a folder without a settings file means every default.
pub(crate) fn effective_or_default(file: &Path) -> Result<Config, Failure> {
    if file.exists() {
        return effective(file);
    }
    from_text("")
}

fn read(file: &Path) -> Result<String, Failure> {
    std::fs::read_to_string(file)
        .map_err(|_| Failure::from(format!("{} cannot be read", file.display())))
}

fn line(kind: &str, issue: &Issue) -> String {
    format!("{kind}: {issue}")
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

pub(crate) fn check(file: &Path, json: bool) -> Result<u8, Failure> {
    let checked = check_text(&read(file)?, &own_variables());
    let code = if checked.problems.is_empty() {
        0
    } else {
        FAILED
    };
    if json {
        let list = |issues: &[Issue]| -> Vec<Value> {
            issues
                .iter()
                .map(|i| serde_json::json!({ "key": i.path, "message": i.message }))
                .collect()
        };
        out(serde_json::json!({
            "problems": list(&checked.problems),
            "warnings": list(&checked.warnings),
        })
        .to_string());
        return Ok(code);
    }
    for issue in &checked.problems {
        out(line("Problem", issue));
    }
    for issue in &checked.warnings {
        out(line("Warning", issue));
    }
    out(format!(
        "{}, {}.",
        count(checked.problems.len(), "problem"),
        count(checked.warnings.len(), "warning")
    ));
    Ok(code)
}

/// The names of the fields that refer to a key.
fn secret_fields() -> Vec<&'static str> {
    config::KEYS
        .iter()
        .chain(config::BLOCKS.iter().flat_map(|b| b.fields.iter()))
        .filter(|d| matches!(d.ty, config::Ty::Secret))
        .map(|d| d.key())
        .collect()
}

/// `key = value` for every leaf; a reference to a key says only that there is one.
fn leaves(value: &Value, path: &str, hidden: &[&str], lines: &mut Vec<String>) {
    let join = |name: &str| {
        if path.is_empty() {
            name.to_string()
        } else {
            format!("{path}.{name}")
        }
    };
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                if hidden.contains(&name.as_str()) && !field.is_null() {
                    lines.push(format!("{} = (a key is set; not shown)", join(name)));
                } else {
                    leaves(field, &join(name), hidden, lines);
                }
            }
        }
        Value::Array(items) if items.iter().any(Value::is_object) => {
            for (i, item) in items.iter().enumerate() {
                let id = item["id"]
                    .as_str()
                    .map_or_else(|| i.to_string(), str::to_string);
                leaves(item, &join(&id), hidden, lines);
            }
        }
        Value::Null => {}
        other @ (Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_)) => {
            lines.push(format!("{path} = {other}"));
        }
    }
}

pub(crate) fn show(file: &Path, json: bool) -> Result<u8, Failure> {
    let checked = check_text(&read(file)?, &own_variables());
    if !checked.problems.is_empty() {
        for issue in &checked.problems {
            out(line("Problem", issue));
        }
        return Err(Failure::refused(
            "The settings file cannot be used, so it is not shown.",
        ));
    }
    let mut lines = Vec::new();
    let value = serde_json::to_value(&checked.config)
        .map_err(|_| Failure::from("the settings could not be written"))?;
    leaves(&value, "", &secret_fields(), &mut lines);
    let fingerprint = config::fingerprint(&checked.config);
    if json {
        let values: serde_json::Map<String, Value> = lines
            .iter()
            .filter_map(|l| l.split_once(" = "))
            .map(|(k, v)| {
                let value = serde_json::from_str(v).unwrap_or_else(|_| Value::from(v));
                (k.to_string(), value)
            })
            .collect();
        out(serde_json::json!({ "values": values, "fingerprint": fingerprint }).to_string());
    } else {
        for l in lines {
            out(l);
        }
        out(format!("fingerprint = {fingerprint}"));
    }
    Ok(0)
}
