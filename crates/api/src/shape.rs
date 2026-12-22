//! What a request or an answer looks like, said once: each type is declared through a macro
//! that writes the Rust struct and its JSON schema together, so the OpenAPI document cannot
//! drift from the code that reads and writes the JSON.

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The named schemas met while describing types.
#[derive(Default)]
pub struct Defs(pub BTreeMap<String, Value>);

impl Defs {
    /// Registers `name` once and returns a reference to it.
    pub fn named(&mut self, name: &str, build: impl FnOnce(&mut Defs) -> Value) -> Value {
        if !self.0.contains_key(name) {
            // Held by a placeholder first, so that a type may mention itself.
            self.0.insert(name.to_string(), Value::Null);
            let schema = build(self);
            self.0.insert(name.to_string(), schema);
        }
        json!({ "$ref": format!("#/components/schemas/{name}") })
    }
}

pub trait Shape {
    /// True for a field that may be left out of a request.
    const OPTIONAL: bool = false;
    fn shape(defs: &mut Defs) -> Value;
}

macro_rules! plain {
    ($($t:ty => $json:tt),+ $(,)?) => {
        $(impl Shape for $t {
            fn shape(_: &mut Defs) -> Value {
                json!({ "type": $json })
            }
        })+
    };
}

plain!(String => "string", bool => "boolean", u16 => "integer", u32 => "integer",
    u64 => "integer", usize => "integer", i32 => "integer", i64 => "integer", f64 => "number");

impl Shape for Value {
    fn shape(_: &mut Defs) -> Value {
        json!({})
    }
}

impl Shape for Map<String, Value> {
    fn shape(_: &mut Defs) -> Value {
        json!({ "type": "object" })
    }
}

impl<T: Shape> Shape for Option<T> {
    const OPTIONAL: bool = true;
    fn shape(defs: &mut Defs) -> Value {
        json!({ "anyOf": [T::shape(defs), { "type": "null" }] })
    }
}

impl<T: Shape> Shape for Vec<T> {
    fn shape(defs: &mut Defs) -> Value {
        json!({ "type": "array", "items": T::shape(defs) })
    }
}

impl<T: Shape> Shape for BTreeMap<String, T> {
    fn shape(defs: &mut Defs) -> Value {
        json!({ "type": "object", "additionalProperties": T::shape(defs) })
    }
}

/// A closed object from its fields: (name, optional, schema).
pub fn object(fields: Vec<(&str, bool, Value)>) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for (name, optional, schema) in fields {
        if !optional {
            required.push(Value::String(name.to_string()));
        }
        properties.insert(name.to_string(), schema);
    }
    json!({ "type": "object", "additionalProperties": false, "properties": properties, "required": required })
}

/// Answer types: written out as JSON.
macro_rules! answer {
    ($($(#[$m:meta])* struct $name:ident { $($(#[$fm:meta])* $f:ident : $t:ty),* $(,)? })+) => {
        $(
            $(#[$m])*
            #[derive(serde::Serialize, Clone, Debug)]
            pub struct $name { $($(#[$fm])* pub $f: $t),* }
            impl $crate::shape::Shape for $name {
                fn shape(defs: &mut $crate::shape::Defs) -> serde_json::Value {
                    defs.named(stringify!($name), |defs| {
                        $crate::shape::object(vec![$((
                            stringify!($f).trim_start_matches("r#"),
                            <$t as $crate::shape::Shape>::OPTIONAL,
                            <$t as $crate::shape::Shape>::shape(defs),
                        )),*])
                    })
                }
            }
        )+
    };
}

/// Request types: read strictly (an unknown field is refused).
macro_rules! request {
    ($($(#[$m:meta])* struct $name:ident { $($(#[$fm:meta])* $f:ident : $t:ty),* $(,)? })+) => {
        $(
            $(#[$m])*
            #[derive(serde::Deserialize, Clone, Debug)]
            #[serde(deny_unknown_fields)]
            pub struct $name { $($(#[$fm])* pub $f: $t),* }
            impl $crate::shape::Shape for $name {
                fn shape(defs: &mut $crate::shape::Defs) -> serde_json::Value {
                    defs.named(stringify!($name), |defs| {
                        $crate::shape::object(vec![$((
                            stringify!($f).trim_start_matches("r#"),
                            <$t as $crate::shape::Shape>::OPTIONAL,
                            <$t as $crate::shape::Shape>::shape(defs),
                        )),*])
                    })
                }
            }
        )+
    };
}

pub(crate) use {answer, request};
