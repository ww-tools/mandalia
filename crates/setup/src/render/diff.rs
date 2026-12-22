//! The changes between two renderings, for `config::patch`. Setup never writes
//! a file whole once it exists: it asks for the keys whose answers changed, and
//! everything else in the file, a comment or a hand edit, stays as it is.

use super::personal::Look;
use config::{Change, Config};
use serde_json::{Map, Value};

fn present(value: Option<&Value>) -> Option<&Value> {
    value.filter(|v| !v.is_null())
}

/// A key or block field: set it, or take it out when the new rendering has none.
fn set_or_reset(path: String, before: Option<&Value>, after: Option<&Value>) -> Option<Change> {
    match (present(before), present(after)) {
        (a, b) if a == b => None,
        (_, Some(value)) => Some(Change::Set {
            path,
            value: value.clone(),
        }),
        (Some(_), None) => Some(Change::Reset { path }),
        (None, None) => None,
    }
}

/// The blocks of one kind by id: a list of objects with an `id`, or a map.
fn blocks(config: &Value, kind: &str) -> Vec<(String, Map<String, Value>)> {
    match config.get(kind) {
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|item| {
                let object = item.as_object()?;
                Some((object.get("id")?.as_str()?.to_string(), object.clone()))
            })
            .collect(),
        Some(Value::Object(map)) => map
            .iter()
            .filter_map(|(id, item)| Some((id.clone(), item.as_object()?.clone())))
            .collect(),
        Some(_) | None => Vec::new(),
    }
}

fn block_changes(kind: &str, before: &Value, after: &Value, out: &mut Vec<Change>) {
    let (old, new) = (blocks(before, kind), blocks(after, kind));
    let find = |list: &[(String, Map<String, Value>)], id: &str| {
        list.iter()
            .find(|(other, _)| other == id)
            .map(|(_, f)| f.clone())
    };
    for (id, _) in &old {
        if find(&new, id).is_none() {
            out.push(Change::RemoveBlock {
                kind: kind.to_string(),
                id: id.clone(),
            });
        }
    }
    for (id, fields) in &new {
        let Some(was) = find(&old, id) else {
            let fields = fields
                .iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            out.push(Change::AddBlock {
                kind: kind.to_string(),
                fields,
            });
            continue;
        };
        let mut names: Vec<&String> = fields.keys().chain(was.keys()).collect();
        names.sort();
        names.dedup();
        for name in names.into_iter().filter(|name| name.as_str() != "id") {
            let path = format!("{kind}.{id}.{name}");
            out.extend(set_or_reset(path, was.get(name), fields.get(name)));
        }
    }
}

/// What to change in a `config.toml` that was made from `before` so that it
/// says `after`. Equal renderings give no change at all.
pub fn settings_changes(before: &Config, after: &Config) -> Vec<Change> {
    let (old, new) = match (serde_json::to_value(before), serde_json::to_value(after)) {
        (Ok(old), Ok(new)) => (old, new),
        (Err(_), _) | (_, Err(_)) => return Vec::new(),
    };
    let mut out = Vec::new();
    for def in config::KEYS {
        let (was, now) = (before.get(def.path), after.get(def.path));
        out.extend(set_or_reset(
            def.path.to_string(),
            was.as_ref(),
            now.as_ref(),
        ));
    }
    for block in config::BLOCKS {
        block_changes(block.name, &old, &new, &mut out);
    }
    out
}

/// The same for the four choices of the Look step.
pub fn personal_changes(before: &Look, after: &Look) -> Vec<Change> {
    after
        .iter()
        .filter(|(path, text)| before.get(*path) != Some(*text))
        .map(|(path, text)| Change::Set {
            path: path.clone(),
            value: Value::String(text.clone()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AccountAnswers, Answers};
    use crate::render::{look_of, render_settings};
    use crate::steps::Tables;

    fn render(answers: &Answers) -> Config {
        render_settings(answers, &Tables::load().unwrap()).unwrap()
    }

    fn account(id: &str) -> AccountAnswers {
        AccountAnswers {
            id: id.to_string(),
            option: "claude-code.api_key".to_string(),
            accept_terms: true,
            secret: "env:K".to_string(),
        }
    }

    #[test]
    fn equal_renderings_change_nothing() {
        let config = render(&Answers::default());
        assert_eq!(settings_changes(&config, &config), vec![]);
    }

    #[test]
    fn one_changed_answer_is_one_change() {
        let mut answers = Answers::default();
        let before = render(&answers);
        answers.runner.capacity = 12;
        let changes = settings_changes(&before, &render(&answers));
        assert_eq!(
            changes,
            vec![Change::Set {
                path: "runner.builtin.capacity".to_string(),
                value: serde_json::json!(12)
            }]
        );
    }

    #[test]
    fn an_added_and_a_removed_account_are_block_changes() {
        let mut answers = Answers::default();
        let none = render(&answers);
        answers.runtime_account.push(account("main"));
        let one = render(&answers);
        let added = settings_changes(&none, &one);
        assert!(matches!(&added[..], [Change::AddBlock { kind, .. }] if kind == "runtime_account"));
        let removed = settings_changes(&one, &none);
        assert_eq!(
            removed,
            vec![Change::RemoveBlock {
                kind: "runtime_account".to_string(),
                id: "main".to_string()
            }]
        );
    }

    #[test]
    fn a_changed_model_is_a_change_of_one_field_of_one_block() {
        let mut answers = Answers::default();
        answers.runtime_account.push(account("main"));
        let before = render(&answers);
        answers.profiles.large = Some("big-model".to_string());
        let changes = settings_changes(&before, &render(&answers));
        let paths: Vec<String> = changes
            .iter()
            .map(|c| match c {
                Change::Set { path, .. } => path.clone(),
                other @ (Change::Reset { .. }
                | Change::AddBlock { .. }
                | Change::RemoveBlock { .. }) => format!("{other:?}"),
            })
            .collect();
        assert_eq!(paths, ["profiles.large.account", "profiles.large.model"]);
    }

    #[test]
    fn applying_the_changes_to_the_old_text_gives_the_new_settings() {
        let mut answers = Answers::default();
        let before = render(&answers);
        answers.runtime_account.push(account("main"));
        answers.forge.push(AccountAnswers {
            id: "gh".to_string(),
            option: "github.token".to_string(),
            accept_terms: false,
            secret: "env:T".to_string(),
        });
        answers.instance.parallel_steps = 3;
        answers.profiles.small = Some("m".to_string());
        answers.folders.repositories = vec!["/work/alpha".to_string()];
        let after = render(&answers);
        let text = config::render(&before);
        let patched = config::patch(&text, &settings_changes(&before, &after)).unwrap();
        let parsed = config::parse(&patched).config;
        assert_eq!(
            config::canonical_settings(&parsed),
            config::canonical_settings(&after)
        );
        assert_eq!(parsed, after);
        // And back again.
        let back = config::patch(&patched, &settings_changes(&after, &before)).unwrap();
        assert_eq!(config::parse(&back).config, before);
    }

    #[test]
    fn look_changes_name_only_the_keys_that_changed() {
        let mut answers = Answers::default();
        let before = look_of(&answers);
        answers.look.light = "day".to_string();
        let changes = personal_changes(&before, &look_of(&answers));
        assert_eq!(
            changes,
            vec![Change::Set {
                path: "look.light".to_string(),
                value: serde_json::json!("day")
            }]
        );
        assert_eq!(personal_changes(&before, &before), vec![]);
    }
}
