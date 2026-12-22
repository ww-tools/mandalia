//! The OpenAPI description, made from the route table.

use crate::routes::{Control, Input, Output, ROUTES, Route};
use crate::shape::{Defs, Shape};
use crate::types::ErrorBody;
use domain::names;
use serde_json::{Map, Value, json};

fn parameters(route: &Route) -> Vec<Value> {
    let in_path = route.path.split('/').filter_map(|part| {
        let name = part.strip_prefix('{')?.strip_suffix('}')?;
        Some(
            json!({ "name": name, "in": "path", "required": true, "schema": { "type": "string" } }),
        )
    });
    let in_query = route
        .query
        .iter()
        .map(|name| json!({ "name": name, "in": "query", "required": false, "schema": { "type": "string" } }));
    let key = route.command.then(|| {
        json!({ "name": "Idempotency-Key", "in": "header", "required": false, "schema": { "type": "string" } })
    });
    in_path.chain(in_query).chain(key).collect()
}

fn operation(route: &Route, defs: &mut Defs) -> Value {
    let ok = match route.output {
        Output::Json(schema) => json!({ "application/json": { "schema": schema(defs) } }),
        Output::Other(content_type) => json!({ content_type: {} }),
    };
    let error = ErrorBody::shape(defs);
    let mut out = json!({
        "summary": route.summary,
        "x-role": route.role.as_str(),
        "parameters": parameters(route),
        "responses": {
            "200": { "description": "Done.", "content": ok },
            "default": { "description": "Refused.", "content": { "application/json": { "schema": error } } }
        }
    });
    let body = match route.input {
        Input::None => None,
        Input::Json(schema) => Some(json!({ "application/json": { "schema": schema(defs) } })),
        Input::Bytes => Some(json!({ "application/octet-stream": {} })),
    };
    if let Some(content) = body {
        out["requestBody"] = json!({ "content": content });
    }
    match route.control {
        Control::App(id) => out["x-app-control"] = json!(id),
        Control::Shows(view) => out["x-app-view"] = json!(view),
        Control::Automation(why) => out["x-automation-only"] = json!(why),
    }
    out
}

/// The document served at `/api/v1/openapi.json`.
pub fn document() -> Value {
    let mut defs = Defs::default();
    let mut paths = Map::new();
    for route in ROUTES {
        let entry = paths
            .entry(route.path.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(entry) = entry {
            entry.insert(route.method.to_lowercase(), operation(route, &mut defs));
        }
    }
    let schemas: Map<String, Value> = defs.0.into_iter().collect();
    json!({
        "openapi": "3.1.0",
        "info": { "title": names::PRODUCT, "version": names::VERSION },
        "paths": paths,
        "components": { "schemas": schemas }
    })
}
