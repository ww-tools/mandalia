//! What each command that speaks to the kernel sends: its words and options turned into the
//! query and the body of one request.

use crate::failure::Failure;
use crate::kernel::Kernel;
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::io::Read;

/// The words and options of one command, as its row of the table allows them.
#[derive(Default)]
pub(crate) struct Parsed {
    pub options: Vec<(&'static str, String)>,
    pub words: VecDeque<String>,
}

impl Parsed {
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.options
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    }

    pub(crate) fn all(&self, name: &str) -> Vec<String> {
        self.options
            .iter()
            .filter(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
            .collect()
    }

    pub(crate) fn word(&mut self, what: &str) -> Result<String, Failure> {
        self.words
            .pop_front()
            .ok_or_else(|| Failure::from(format!("{what} is needed. See: mandalia help")))
    }

    fn required(&self, name: &str) -> Result<String, Failure> {
        self.get(name)
            .map(str::to_string)
            .ok_or_else(|| Failure::from(format!("{name} is needed. See: mandalia help")))
    }
}

#[derive(Default)]
pub(crate) struct Sent {
    pub query: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    /// The one setting that was asked about.
    pub wanted: Option<String>,
}

pub(crate) type Make = fn(&mut Parsed, &Kernel, &str) -> Result<Sent, Failure>;

fn body(value: &Value) -> Result<Sent, Failure> {
    Ok(Sent {
        body: value.to_string().into_bytes(),
        ..Sent::default()
    })
}

/// An object with only the fields that were given.
fn given(fields: Vec<(&str, Option<Value>)>) -> Value {
    Value::Object(
        fields
            .into_iter()
            .filter_map(|(name, value)| Some((name.to_string(), value?)))
            .collect::<Map<_, _>>(),
    )
}

pub(crate) fn nothing(_: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    Ok(Sent::default())
}

/// Every option of a list as a query of the same name.
pub(crate) fn query(parsed: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    let mut sent = Sent::default();
    for (name, value) in &parsed.options {
        let (key, value) = match *name {
            "--after" => ("after", value.clone()),
            "--limit" => ("limit", value.clone()),
            "--project" => ("project", value.clone()),
            "--state" => ("state", value.clone()),
            "--ticket" => ("ticket", value.clone()),
            "--from" => ("from", value.clone()),
            "--path" => ("path", value.clone()),
            "--needs-you" => ("needs_human", "true".to_string()),
            _ => continue,
        };
        sent.query.push((key, value));
    }
    Ok(sent)
}

pub(crate) fn optional_key(parsed: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    Ok(Sent {
        wanted: parsed.words.pop_front(),
        ..Sent::default()
    })
}

pub(crate) fn add_project(parsed: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    let place = parsed.word("A folder or an address")?;
    let source = if place.contains("://") || place.starts_with("git@") {
        json!({ "kind": "address", "url": place })
    } else {
        let folder = std::path::absolute(&place)
            .map_err(|_| Failure::from("that folder cannot be read".to_string()))?;
        json!({ "kind": "folder", "path": folder.display().to_string() })
    };
    body(&given(vec![
        ("source", Some(source)),
        ("name", parsed.get("--name").map(Value::from)),
    ]))
}

fn read_file(path: &str) -> Result<String, Failure> {
    std::fs::read_to_string(path)
        .map_err(|_| Failure::from("the file that was named cannot be read".to_string()))
}

/// The save names the version it was made from, so a change made meanwhile is not lost.
pub(crate) fn save_manifest(
    parsed: &mut Parsed,
    kernel: &Kernel,
    path: &str,
) -> Result<Sent, Failure> {
    let text = read_file(&parsed.required("--file")?)?;
    let version = kernel.read(path)?["version"].clone();
    body(&json!({ "text": text, "version": version }))
}

pub(crate) fn new_ticket(parsed: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    let list = |values: Vec<Value>| (!values.is_empty()).then_some(Value::Array(values));
    let done = parsed
        .all("--done-when")
        .into_iter()
        .map(Value::from)
        .collect();
    let checks = parsed
        .all("--check")
        .into_iter()
        .map(|run| json!({ "kind": "command", "run": run, "says": "The command succeeds." }))
        .collect();
    body(&given(vec![
        ("project", Some(parsed.required("--project")?.into())),
        ("title", Some(parsed.required("--title")?.into())),
        ("body", Some(parsed.get("--body").unwrap_or("").into())),
        (
            "effort",
            Some(parsed.get("--effort").unwrap_or("standard").into()),
        ),
        ("done_when", list(done)),
        ("criteria", list(checks)),
    ]))
}

pub(crate) fn new_draft(parsed: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    let project = parsed.word("A project")?;
    let text = parsed.word("What you want, in quotes,")?;
    body(&json!({ "project": project, "text": text }))
}

pub(crate) fn revise_draft(parsed: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    body(&json!({ "text": parsed.word("What you want, in quotes,")? }))
}

pub(crate) fn restart(parsed: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    body(&given(vec![(
        "change",
        parsed.get("--change").map(Value::from),
    )]))
}

pub(crate) fn answer(parsed: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    body(&json!({ "option": parsed.word("A choice")? }))
}

pub(crate) fn approve(_: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    body(&json!({ "approved": true }))
}

pub(crate) fn reject(parsed: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    body(&given(vec![
        ("approved", Some(false.into())),
        ("note", parsed.get("--note").map(Value::from)),
    ]))
}

/// `KEY VALUE` pairs. A value is read as JSON where the setting is not a text now.
fn pairs(parsed: &mut Parsed, now: &Value) -> Result<Vec<(String, Value)>, Failure> {
    let mut out = Vec::new();
    loop {
        let key = parsed.word("A setting and its value")?;
        let text = parsed.word("A value")?;
        let value = if now[&key].is_string() {
            Value::String(text)
        } else {
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        };
        out.push((key, value));
        if parsed.words.is_empty() {
            return Ok(out);
        }
    }
}

pub(crate) fn set_config(
    parsed: &mut Parsed,
    kernel: &Kernel,
    path: &str,
) -> Result<Sent, Failure> {
    let now = kernel.read(path)?;
    let changes: Map<String, Value> = pairs(parsed, &now["values"])?.into_iter().collect();
    body(&json!({ "version": now["version"], "changes": changes }))
}

/// `look.colours` is the key `colours` of the section `look`.
pub(crate) fn set_personal(parsed: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    let mut sections = Map::new();
    for (key, value) in pairs(parsed, &Value::Null)? {
        let (section, name) = key
            .split_once('.')
            .ok_or_else(|| Failure::from("a choice is written like look.light".to_string()))?;
        if let Some(fields) = sections
            .entry(section.to_string())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
        {
            fields.insert(name.to_string(), value);
        }
    }
    body(&Value::Object(sections))
}

/// The value of a key comes from standard input only, never from the words of the command.
pub(crate) fn secret_value(parsed: &mut Parsed, _: &Kernel, _: &str) -> Result<Sent, Failure> {
    if !parsed.words.is_empty() {
        return Err(Failure::from(
            "the key itself is never typed after the command; send it on standard input"
                .to_string(),
        ));
    }
    let mut value = String::new();
    std::io::stdin()
        .take(64 * 1024)
        .read_to_string(&mut value)
        .map_err(|_| Failure::from("the key could not be read".to_string()))?;
    let value = value.trim_end_matches(['\r', '\n']);
    if value.is_empty() {
        return Err(Failure::from(
            "no key was given on standard input".to_string(),
        ));
    }
    Ok(Sent {
        body: value.as_bytes().to_vec(),
        ..Sent::default()
    })
}

/// A key or a sign-in code comes from standard input only, like every key.
pub(crate) fn setup_step(
    parsed: &mut Parsed,
    kernel: &Kernel,
    path: &str,
) -> Result<Sent, Failure> {
    let action = parsed.word("What to do")?;
    let capacity = parsed
        .get("--capacity")
        .map(|c| {
            c.parse::<u32>()
                .map_err(|_| Failure::from("--capacity is a number".to_string()))
        })
        .transpose()?;
    let source = parsed
        .get("--folder")
        .map(|folder| json!({ "kind": "folder", "path": folder }));
    let option = parsed.get("--option").map(Value::from);
    let account = parsed.get("--account").map(Value::from);
    let accept = parsed.get("--accept-terms").map(|_| Value::from(true));
    let field = parsed.get("--field").unwrap_or("api_key").to_string();
    let mut mapping = None;
    if action == "map_effort" {
        let mut chosen = Map::new();
        loop {
            let effort = parsed.word("A size of work and a model")?;
            chosen.insert(effort, parsed.word("A model")?.into());
            if parsed.words.is_empty() {
                break;
            }
        }
        mapping = Some(Value::Object(chosen));
    }
    let (mut fields, mut code) = (None, None);
    if action == "add_account" || action == "sign_in_code" {
        let value = secret_value(parsed, kernel, path)?;
        let value = String::from_utf8(value.body)
            .map_err(|_| Failure::from("what was given is not text".to_string()))?;
        if action == "add_account" {
            fields = Some(Value::Object(Map::from_iter([(field, value.into())])));
        } else {
            code = Some(Value::from(value));
        }
    }
    body(&given(vec![
        ("action", Some(action.into())),
        ("option", option),
        ("account", account),
        ("accept_terms", accept),
        ("fields", fields),
        ("code", code),
        ("mapping", mapping),
        ("capacity", capacity.map(Value::from)),
        ("source", source),
    ]))
}
