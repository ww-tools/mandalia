//! Helpers the integration tests share.
#![allow(dead_code)]

use config::{BLOCKS, Block, Change, Config, Def, Form, KEYS, Ty, parse};
use serde_json::{Value, json};

pub const EXAMPLE: &str = include_str!("../example.toml");

pub fn example() -> Config {
    let p = parse(EXAMPLE);
    assert_eq!(p.problems, vec![]);
    p.config
}

pub fn to_json(c: &Config) -> Value {
    serde_json::to_value(c).unwrap()
}

pub fn from_json(v: Value) -> Config {
    serde_json::from_value(v).unwrap()
}

/// The element of each repeated block the tests change.
pub fn target(block: &Block) -> &'static str {
    match block.name {
        "project" => "my-site",
        "runtime_account" => "main",
        "forge" => "github",
        _ => "small",
    }
}

/// Every key: plain ones, and each key of each block with the block it belongs to.
pub fn all_keys() -> Vec<(&'static Def, Option<&'static Block>)> {
    let mut out: Vec<(&'static Def, Option<&'static Block>)> =
        KEYS.iter().map(|d| (d, None)).collect();
    for b in BLOCKS {
        out.extend(b.fields.iter().map(|d| (d, Some(b))));
    }
    out
}

/// The path the app writes for a key, with the block's target element in it.
pub fn written_path(def: &Def, block: Option<&Block>) -> String {
    match block {
        None => def.path.to_string(),
        Some(b) => format!("{}.{}.{}", b.name, target(b), def.key()),
    }
}

pub fn slot<'a>(v: &'a mut Value, def: &Def, block: Option<&Block>) -> &'a mut Value {
    match block {
        None => {
            let mut cur = v;
            for part in def.path.split('.') {
                cur = &mut cur[part];
            }
            cur
        }
        Some(b) => {
            let element = match b.form {
                Form::Array => v[b.name]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|e| e["id"] == target(b))
                    .unwrap(),
                Form::Map => &mut v[b.name][target(b)],
            };
            &mut element[def.key()]
        }
    }
}

/// A different, shape-correct value for a key.
pub fn alt(def: &Def, cur: &Value) -> Value {
    match def.ty {
        Ty::Int { min, max } | Ty::Minutes { min, max } => {
            let n = cur.as_i64().unwrap();
            let v = if n < max { n + 1 } else { n - 1 };
            json!(if v < min { n + 1 } else { v })
        }
        Ty::Percent => json!(if cur.as_i64().unwrap() < 100 {
            cur.as_i64().unwrap() + 1
        } else {
            99
        }),
        Ty::Bool => json!(!cur.as_bool().unwrap()),
        Ty::Text { .. } | Ty::Id => json!(format!("{}x", cur.as_str().unwrap_or("alt"))),
        Ty::OneOf(c) => json!(c.iter().find(|x| Some(**x) != cur.as_str()).unwrap()),
        Ty::Money { .. } => json!(cur.as_i64().unwrap() + 1_000_000),
        Ty::Timestamp => json!(if cur.as_str() == Some("2031-02-03T04:05:06Z") {
            "2032-02-03T04:05:06Z"
        } else {
            "2031-02-03T04:05:06Z"
        }),
        Ty::List { choices, .. } => {
            let items = cur.as_array().unwrap();
            if choices.is_empty() {
                let mut v = items.clone();
                v.push(json!("extra"));
                Value::Array(v)
            } else if items.is_empty() {
                json!([choices[0]])
            } else {
                Value::Array(items[1..].to_vec())
            }
        }
        Ty::Secret => json!(if cur.as_str() == Some("secret:alt") {
            "env:ALT"
        } else {
            "secret:alt"
        }),
        Ty::TimeOfDay => json!(if cur.as_str() == Some("09:30") {
            "10:30"
        } else {
            "09:30"
        }),
    }
}

pub fn golden(name: &str, actual: &str) {
    let path = format!("{}/golden/{name}", env!("CARGO_MANIFEST_DIR"));
    if std::env::var("UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, actual).unwrap();
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("golden file {path} is missing; run once with UPDATE_GOLDEN=1"));
    assert_eq!(
        actual,
        want.replace("\r\n", "\n"),
        "golden file {name} differs; if the change is meant, run with UPDATE_GOLDEN=1"
    );
}

pub fn set(path: &str, value: Value) -> Change {
    Change::Set {
        path: path.to_string(),
        value,
    }
}
