//! The answers of the kernel as plain lines. `--json` prints an answer as it came.

use serde_json::Value;

/// How a command shows what the kernel answered.
#[derive(Clone, Copy)]
pub(crate) enum Show {
    /// A page of things, one line each, with these fields.
    List(&'static [&'static str]),
    /// Every field that has a value, one line each.
    Record,
    Status,
    /// One field that is a text, printed as it is.
    Text(&'static str),
    /// The settings, or the one setting that was named.
    Values,
    /// What the settings mean, or the one that was named.
    Schema,
    /// What a request changed: each file's patch, and how many files are not listed.
    Diff,
}

fn words(name: &str) -> String {
    name.replace('_', " ")
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::Bool(b) => Some(if *b { "yes" } else { "no" }.to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => Some(s.clone()),
        Value::Array(items) if items.iter().all(|i| !i.is_object() && !i.is_array()) => Some(
            items
                .iter()
                .filter_map(scalar)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        Value::Array(_) | Value::Object(_) => None,
    }
}

fn record(value: &Value, indent: usize, lines: &mut Vec<String>) {
    let pad = " ".repeat(indent);
    let Some(fields) = value.as_object() else {
        lines.extend(scalar(value).map(|s| format!("{pad}{s}")));
        return;
    };
    for (name, field) in fields {
        match field {
            Value::Object(money) if money.get("at_least") == Some(&Value::Bool(true)) => {
                let part = |key: &str| money.get(key).and_then(scalar).unwrap_or_default();
                lines.push(format!(
                    "{pad}{}: at least {} {}",
                    words(name),
                    part("amount"),
                    part("currency")
                ));
            }
            Value::Object(_) => {
                lines.push(format!("{pad}{}:", words(name)));
                record(field, indent + 2, lines);
            }
            Value::Array(items) if scalar(field).is_none() => {
                lines.push(format!("{pad}{}:", words(name)));
                for item in items {
                    let before = lines.len();
                    record(item, indent + 4, lines);
                    if let Some(first) = lines.get_mut(before) {
                        first.replace_range(indent + 2..indent + 3, "-");
                    }
                }
            }
            other @ (Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Array(_)) => {
                if let Some(text) = scalar(other).filter(|t| !t.is_empty()) {
                    lines.push(format!("{pad}{}: {text}", words(name)));
                }
            }
        }
    }
}

fn cell(item: &Value, path: &str) -> String {
    path.split('.')
        .try_fold(item, |v, part| v.get(part))
        .and_then(scalar)
        .unwrap_or_else(|| "-".to_string())
        .replace('\n', " ")
}

fn list(value: &Value, columns: &[&str]) -> Vec<String> {
    let items = value["items"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        return vec!["Nothing here yet.".to_string()];
    }
    let rows: Vec<Vec<String>> = items
        .iter()
        .map(|item| columns.iter().map(|c| cell(item, c)).collect())
        .collect();
    let widths: Vec<usize> = (0..columns.len())
        .map(|i| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0))
        .collect();
    let mut lines: Vec<String> = rows
        .iter()
        .map(|row| {
            let cells: Vec<String> = row
                .iter()
                .zip(&widths)
                .map(|(text, width)| format!("{text:<width$}"))
                .collect();
            cells.join("  ").trim_end().to_string()
        })
        .collect();
    if let Some(next) = value["next"].as_str() {
        lines.push(format!("There is more: add --after {next}"));
    }
    lines
}

fn diff(value: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    for file in value["files"].as_array().into_iter().flatten() {
        // Not a cell: the lines of a patch stay lines.
        let path = cell(file, "path");
        let patch = file["patch"].as_str().unwrap_or_default();
        let (added, removed) = (cell(file, "added"), cell(file, "removed"));
        lines.push(format!("{path}  +{added} -{removed}"));
        lines.extend(patch.lines().map(str::to_string));
    }
    if lines.is_empty() {
        lines.push("Nothing has changed yet.".to_string());
    }
    if let Some(n) = value["left_out"].as_u64().filter(|n| *n > 0) {
        lines.push(format!("Files not shown: {n}"));
    }
    lines
}

fn status(value: &Value) -> Vec<String> {
    let text = |v: &Value| scalar(v).unwrap_or_default();
    let instance = &value["instance"];
    let mut lines = vec![
        format!(
            "{} (version {})",
            text(&instance["name"]),
            text(&instance["version"])
        ),
        format!(
            "Settings fingerprint: {}",
            text(&instance["settings_fingerprint"])
        ),
        format!(
            "New work: {}",
            if value["paused"] == Value::Bool(true) {
                "paused"
            } else {
                "starting by itself"
            }
        ),
    ];
    let counts = &value["counts"];
    for (label, key) in [
        ("Waiting", "waiting"),
        ("Being built", "building"),
        ("Being checked", "checking"),
        ("Ready for you", "ready_for_you"),
        ("Done today", "done_today"),
        ("Needs you", "needs_you"),
    ] {
        lines.push(format!("{label}: {}", text(&counts[key])));
    }
    lines.push(format!(
        "Workers busy: {} of {}",
        text(&counts["workers_busy"]),
        text(&counts["workers_total"])
    ));
    for banner in value["banners"].as_array().into_iter().flatten() {
        let what = ["summary", "label", "keys", "kind"]
            .iter()
            .find_map(|k| scalar(&banner[*k]))
            .unwrap_or_default();
        let note = match banner["kind"].as_str() {
            Some("config_undone") => "A change to this setting was undone: ",
            Some("restart_needed") => "Waiting for a restart: ",
            Some(_) | None => "Problem: ",
        };
        lines.push(format!("{note}{what}"));
    }
    lines
}

/// Marks that change the order in which the letters around them are shown.
fn reorders(c: char) -> bool {
    matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Text from a request, an agent or a worker, without the characters that would steer the
/// terminal or make a line read as something it is not. New lines and tabs stay.
pub(crate) fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| (!c.is_control() || matches!(c, '\n' | '\t')) && !reorders(*c))
        .collect()
}

pub(crate) fn render(show: Show, value: &Value, wanted: Option<&str>) -> Vec<String> {
    lines(show, value, wanted)
        .iter()
        .map(|l| clean(l))
        .collect()
}

fn lines(show: Show, value: &Value, wanted: Option<&str>) -> Vec<String> {
    match show {
        Show::List(columns) => list(value, columns),
        Show::Status => status(value),
        Show::Diff => diff(value),
        Show::Text(field) => vec![
            value[field]
                .as_str()
                .unwrap_or("")
                .trim_end_matches('\n')
                .to_string(),
        ],
        Show::Values => value["values"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| wanted.is_none_or(|w| w == key.as_str()))
            .map(|(key, v)| {
                let locked = value["locked"][key].as_str();
                let shown = scalar(v).unwrap_or_else(|| "(not shown)".to_string());
                match locked {
                    Some(why) => format!("{key} = {shown}  ({why})"),
                    None => format!("{key} = {shown}"),
                }
            })
            .collect(),
        Show::Schema => value["fields"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|f| wanted.is_none_or(|w| f["key"] == w))
            .map(|f| {
                let text = |name: &str| scalar(&f[name]).unwrap_or_default();
                format!("{}: {}. {}", text("key"), text("label"), text("help"))
            })
            .collect(),
        Show::Record => {
            let mut lines = Vec::new();
            record(value, 0, &mut lines);
            lines
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_list_lines_up_and_says_when_there_is_more() {
        let page = json!({ "items": [{ "id": "a", "n": 1 }, { "id": "long" }], "next": "2" });
        assert_eq!(
            render(Show::List(&["id", "n"]), &page, None),
            ["a     1", "long  -", "There is more: add --after 2"]
        );
        let none = json!({ "items": [] });
        assert_eq!(
            render(Show::List(&["id"]), &none, None),
            ["Nothing here yet."]
        );
    }

    #[test]
    fn a_cost_that_is_not_all_known_reads_at_least() {
        let money = json!({ "cost": { "amount": 1.5, "currency": "USD", "at_least": true } });
        assert_eq!(
            render(Show::Record, &money, None),
            ["cost: at least 1.5 USD"]
        );
    }

    #[test]
    fn text_from_elsewhere_cannot_steer_the_terminal() {
        let page = json!({ "items": [{ "title": "a\u{1b}]0;x\u{7}b\rc\u{9b}d" }] });
        assert_eq!(render(Show::List(&["title"]), &page, None), ["a]0;xbcd"]);
        let value = json!({ "text": "one\n\ttwo\u{1b}[2J" });
        assert_eq!(render(Show::Text("text"), &value, None), ["one\n\ttwo[2J"]);
    }

    #[test]
    fn text_from_elsewhere_cannot_reorder_what_is_read() {
        let value = json!({ "text": "a\u{202e}b\u{2066}c\u{200f}d\u{2069}" });
        assert_eq!(render(Show::Text("text"), &value, None), ["abcd"]);
    }

    #[test]
    fn a_change_shows_each_file_and_says_what_is_not_shown() {
        let value = json!({
            "files": [{ "path": "a\u{1b}[2J", "added": 1, "removed": 0, "patch": "@@\n+x\u{1b}\n" }],
            "left_out": 2,
        });
        assert_eq!(
            render(Show::Diff, &value, None),
            ["a[2J  +1 -0", "@@", "+x", "Files not shown: 2"]
        );
    }

    #[test]
    fn a_record_leaves_out_what_has_no_value() {
        let value = json!({ "a_b": "x", "none": null, "list": [{ "k": 1, "l": 2 }] });
        assert_eq!(
            render(Show::Record, &value, None),
            ["a b: x", "list:", "  - k: 1", "    l: 2"]
        );
    }
}
