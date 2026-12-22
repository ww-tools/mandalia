//! Checking one written value against its definition, and moving values between the file's
//! form (`toml`) and the stored form (`serde_json`).
//!
//! No message here repeats the value it was given: a value written where a reference belongs
//! must never be echoed.

use crate::def::{Def, MICROS, Ty};
use domain::names::PRODUCT;
use serde_json::{Map, Value as Json};
use toml::Value as Toml;

fn int_of(v: &Toml) -> Option<i64> {
    if let Toml::Integer(n) = v {
        Some(*n)
    } else {
        None
    }
}

fn str_of(v: &Toml) -> Option<&str> {
    if let Toml::String(s) = v {
        Some(s)
    } else {
        None
    }
}

fn whole(v: &Toml, min: i64, max: i64, what: &str) -> Result<Json, String> {
    if let Some(n) = int_of(v)
        && (min..=max).contains(&n)
    {
        return Ok(Json::from(n));
    }
    Err(format!("must be {what} from {min} to {max}"))
}

/// A name: a lowercase letter, then up to 31 lowercase letters, digits, `-` or `_`.
pub(crate) fn valid_id(s: &str) -> bool {
    let mut chars = s.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_lowercase());
    first_ok
        && s.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn valid_word(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}

/// `secret:<name>`, `env:<NAME>` or `file:<path>`.
pub(crate) fn valid_reference(s: &str) -> bool {
    if let Some(name) = s.strip_prefix("secret:") {
        return !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    }
    if let Some(name) = s.strip_prefix("env:") {
        let mut chars = name.chars();
        let first_ok = chars
            .next()
            .is_some_and(|c| c.is_ascii_uppercase() || c == '_');
        return first_ok
            && name.len() <= 64
            && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    }
    if let Some(path) = s.strip_prefix("file:") {
        return !path.is_empty() && path.len() <= 1024 && !path.chars().any(char::is_control);
    }
    false
}

fn digits(s: &str, from: usize, to: usize) -> Option<u32> {
    s.get(from..to)
        .filter(|t| t.bytes().all(|c| c.is_ascii_digit()))?
        .parse()
        .ok()
}

/// `YYYY-MM-DDTHH:MM:SSZ` with a real date and time.
pub(crate) fn valid_timestamp(s: &str) -> bool {
    let b = s.as_bytes();
    let shape = b.len() == 20
        && [
            (4, b'-'),
            (7, b'-'),
            (10, b'T'),
            (13, b':'),
            (16, b':'),
            (19, b'Z'),
        ]
        .iter()
        .all(|(i, c)| b.get(*i) == Some(c));
    let (Some(year), Some(month), Some(day)) = (digits(s, 0, 4), digits(s, 5, 7), digits(s, 8, 10))
    else {
        return false;
    };
    let (Some(hour), Some(minute), Some(second)) =
        (digits(s, 11, 13), digits(s, 14, 16), digits(s, 17, 19))
    else {
        return false;
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u32::from(leap),
        _ => 0,
    };
    shape && day >= 1 && day <= days && hour < 24 && minute < 60 && second < 60
}

fn valid_time_of_day(s: &str) -> bool {
    s.is_empty()
        || (s.len() == 5
            && s.get(2..3) == Some(":")
            && digits(s, 0, 2).is_some_and(|h| h < 24)
            && digits(s, 3, 5).is_some_and(|m| m < 60))
}

fn money(v: &Toml, max_units: i64) -> Result<Json, String> {
    let micros = match v {
        Toml::Integer(n) => n.checked_mul(MICROS),
        Toml::Float(f) if f.is_finite() && *f >= 0.0 && *f <= max_units as f64 => {
            Some((f * MICROS as f64).round() as i64)
        }
        Toml::Float(_)
        | Toml::String(_)
        | Toml::Boolean(_)
        | Toml::Datetime(_)
        | Toml::Array(_)
        | Toml::Table(_) => None,
    };
    match micros {
        Some(m) if (0..=max_units.saturating_mul(MICROS)).contains(&m) => Ok(Json::from(m)),
        Some(_) | None => Err(format!("must be an amount from 0 to {max_units}")),
    }
}

fn text(v: &Toml, min: usize, max: usize) -> Result<Json, String> {
    let Some(s) = str_of(v) else {
        return Err("must be text".to_string());
    };
    let len = s.chars().count();
    if len < min || len > max {
        return Err(if min == 0 {
            format!("must be at most {max} characters")
        } else {
            format!("must be {min} to {max} characters")
        });
    }
    if s.chars().any(char::is_control) {
        return Err("must not contain line breaks or control characters".to_string());
    }
    Ok(Json::String(s.to_string()))
}

fn one_of(v: &Toml, choices: &[&str]) -> Result<Json, String> {
    if let Some(s) = str_of(v)
        && choices.contains(&s)
    {
        return Ok(Json::String(s.to_string()));
    }
    Err(format!("must be one of: {}", choices.join(", ")))
}

fn list(v: &Toml, choices: &[&str], max_items: usize) -> Result<Json, String> {
    let Toml::Array(items) = v else {
        return Err("must be a list of text".to_string());
    };
    if items.len() > max_items {
        return Err(format!("must have at most {max_items} items"));
    }
    let mut out: Vec<Json> = Vec::new();
    for item in items {
        let Some(s) = str_of(item) else {
            return Err("must be a list of text".to_string());
        };
        if choices.is_empty() && !valid_word(s) {
            return Err(
                "every item must be a short word of letters, digits, `.`, `_`, `:` or `-`"
                    .to_string(),
            );
        }
        if !choices.is_empty() && !choices.contains(&s) {
            return Err(format!("every item must be one of: {}", choices.join(", ")));
        }
        let j = Json::String(s.to_string());
        if out.contains(&j) {
            return Err("must not repeat an item".to_string());
        }
        out.push(j);
    }
    Ok(Json::Array(out))
}

/// Check a written value; on success return it in its stored form.
pub(crate) fn check(def: &Def, v: &Toml) -> Result<Json, String> {
    match def.ty {
        Ty::Int { min, max } => whole(v, min, max, "a whole number"),
        Ty::Percent => whole(v, 0, 100, "a whole number"),
        Ty::Minutes { min, max } => whole(v, min, max, "a number of minutes"),
        Ty::Bool => {
            if let Toml::Boolean(b) = v {
                Ok(Json::Bool(*b))
            } else {
                Err("must be true or false".to_string())
            }
        }
        Ty::Text { min, max } => text(v, min, max),
        Ty::Id => match str_of(v) {
            Some(s) if valid_id(s) => Ok(Json::String(s.to_string())),
            Some(_) | None => Err("must be a short name: lowercase letters, digits, `-` and `_`, starting with a letter".to_string()),
        },
        Ty::OneOf(choices) => one_of(v, choices),
        Ty::Money { max_units } => money(v, max_units),
        Ty::Timestamp => {
            let written = match v {
                Toml::Datetime(d) => Some(d.to_string()),
                Toml::String(s) => Some(s.clone()),
                Toml::Integer(_) | Toml::Float(_) | Toml::Boolean(_) | Toml::Array(_) | Toml::Table(_) => None,
            };
            match written {
                Some(s) if valid_timestamp(&s) => Ok(Json::String(s)),
                Some(_) | None => Err("must be a date and time in UTC, like 2027-01-10T00:00:00Z".to_string()),
            }
        }
        Ty::List { choices, max_items } => list(v, choices, max_items),
        Ty::Secret => match str_of(v) {
            Some(s) if valid_reference(s) => Ok(Json::String(s.to_string())),
            Some(_) | None => Err(format!(
                "must be a reference (`secret:<name>`, `env:<NAME>` or `file:<path>`), never the value itself; store the value with `{PRODUCT} secret set`"
            )),
        },
        Ty::TimeOfDay => match str_of(v) {
            Some(s) if valid_time_of_day(s) => Ok(Json::String(s.to_string())),
            Some(_) | None => Err("must be a time like 22:00, or empty".to_string()),
        },
    }
}

/// A JSON value as the file's value, without checking it.
pub(crate) fn json_to_toml(v: &Json) -> Option<Toml> {
    match v {
        Json::Bool(b) => Some(Toml::Boolean(*b)),
        Json::Number(n) => n
            .as_i64()
            .map(Toml::Integer)
            .or_else(|| n.as_f64().map(Toml::Float)),
        Json::String(s) => Some(Toml::String(s.clone())),
        Json::Array(items) => items
            .iter()
            .map(json_to_toml)
            .collect::<Option<Vec<_>>>()
            .map(Toml::Array),
        Json::Null | Json::Object(_) => None,
    }
}

/// A stored value as the file writes it.
pub(crate) fn to_toml(def: &Def, v: &Json) -> Option<Toml> {
    if let Ty::Money { .. } = def.ty {
        let m = v.as_i64()?;
        return Some(if m % MICROS == 0 {
            Toml::Integer(m / MICROS)
        } else {
            Toml::Float(m as f64 / MICROS as f64)
        });
    }
    json_to_toml(v)
}

/// Set a dotted path in a JSON object, making the objects on the way.
pub(crate) fn set_path(root: &mut Json, path: &str, value: Json) {
    let mut cur = root;
    let mut parts = path.split('.').peekable();
    while let Some(part) = parts.next() {
        if !cur.is_object() {
            *cur = Json::Object(Map::new());
        }
        let Some(obj) = cur.as_object_mut() else {
            return;
        };
        if parts.peek().is_none() {
            obj.insert(part.to_string(), value);
            return;
        }
        cur = obj
            .entry(part.to_string())
            .or_insert_with(|| Json::Object(Map::new()));
    }
}

/// Read a dotted path from a JSON object.
pub(crate) fn get_path<'a>(root: &'a Json, path: &str) -> Option<&'a Json> {
    path.split('.').try_fold(root, |cur, part| cur.get(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_need_a_real_date() {
        assert!(valid_timestamp("2027-01-10T00:00:00Z"));
        assert!(valid_timestamp("2028-02-29T23:59:59Z"));
        assert!(!valid_timestamp("2027-02-29T00:00:00Z"));
        assert!(!valid_timestamp("2027-13-01T00:00:00Z"));
        assert!(!valid_timestamp("2027-01-10 00:00:00Z"));
        assert!(!valid_timestamp("2027-01-10T24:00:00Z"));
        assert!(!valid_timestamp("+027-01-10T00:00:00Z"));
    }

    #[test]
    fn references_are_recognised() {
        for good in [
            "secret:runtime.main.api_key",
            "env:MY_KEY",
            "file:/run/secrets/x",
        ] {
            assert!(valid_reference(good), "{good}");
        }
        for bad in [
            "sk-live-123",
            "secret:",
            "env:lower",
            "file:",
            "secret:has space",
            "",
        ] {
            assert!(!valid_reference(bad), "{bad}");
        }
    }

    #[test]
    fn money_keeps_millionths_and_refuses_negatives() {
        let ok = money(&Toml::Float(2.5), 100);
        assert_eq!(ok, Ok(Json::from(2_500_000)));
        assert_eq!(money(&Toml::Integer(3), 100), Ok(Json::from(3_000_000)));
        assert!(money(&Toml::Integer(-1), 100).is_err());
        assert!(money(&Toml::Float(f64::NAN), 100).is_err());
        assert!(money(&Toml::Integer(101), 100).is_err());
    }

    #[test]
    fn set_and_get_path_agree() {
        let mut root = Json::Object(Map::new());
        set_path(&mut root, "a.b.c", Json::from(1));
        assert_eq!(get_path(&root, "a.b.c"), Some(&Json::from(1)));
        assert_eq!(get_path(&root, "a.x"), None);
    }
}
