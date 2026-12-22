//! Arbitrary input to every route. It runs briefly by default; set the variable that ends in
//! `FUZZ_SECONDS` to run for that long.

use crate::support::{As, Kit};
use api::routes::{ROUTES, Route};
use domain::names;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};
use serde_json::Value;
use std::time::{Duration, Instant};

fn duration() -> Duration {
    let name = format!("{}FUZZ_SECONDS", names::ENV_PREFIX);
    let seconds = std::env::var(name).ok().and_then(|v| v.parse().ok());
    Duration::from_secs(seconds.unwrap_or(2))
}

fn json_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        "[ -~]{0,12}".prop_map(Value::from),
        Just(Value::from("a-1")),
        Just(Value::from("demo")),
    ];
    let key = prop_oneof![
        Just("project"),
        Just("title"),
        Just("body"),
        Just("effort"),
        Just("option"),
        Just("approved"),
        Just("runner"),
        Just("attempt"),
        Just("report"),
        Just("source"),
        Just("kind"),
        Just("path"),
        Just("text"),
        Just("version"),
        Just("labels"),
        Just("capacity"),
        Just("modes"),
        Just("agent"),
    ];
    leaf.prop_recursive(3, 24, 6, move |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::from),
            prop::collection::btree_map(key.clone(), inner, 0..6).prop_map(|m| Value::Object(
                m.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
            )),
        ]
    })
}

fn input() -> impl Strategy<Value = (usize, String, Vec<u8>, String)> {
    let body = prop_oneof![
        prop::collection::vec(any::<u8>(), 0..200),
        json_value().prop_map(|v| v.to_string().into_bytes()),
    ];
    (
        0..ROUTES.len(),
        "[a-zA-Z0-9%._-]{1,20}",
        body,
        "([a-z]{1,8}=[a-zA-Z0-9%._-]{0,10}&?){0,3}",
    )
}

fn address(route: &Route, part: &str, query: &str) -> String {
    let mut path: Vec<&str> = Vec::new();
    for piece in route.path.split('/') {
        path.push(if piece.starts_with('{') { part } else { piece });
    }
    format!("{}?{query}", path.join("/"))
}

/// What a request without a right to it must not change.
fn records(kit: &Kit) -> (bool, usize, usize, u64) {
    let newest = kit.get("/api/v1/activity?limit=1").ok()["items"][0]["seq"]
        .as_u64()
        .unwrap_or(0);
    kit.engine
        .read(|s| (s.is_paused(), s.tickets().len(), s.projects().len(), newest))
}

fn run(with_credential: bool) {
    let kit = Kit::new();
    let project = kit.project();
    kit.ticket(&project, "add a page");
    let worker = kit
        .post("/api/v1/runners/tokens", &serde_json::json!({}))
        .ok()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let before = records(&kit);
    let mut runner = TestRunner::new(Config {
        cases: 64,
        failure_persistence: None,
        ..Config::default()
    });
    let end = Instant::now() + duration();
    loop {
        runner
            .run(&input(), |(which, part, body, query)| {
                let route = &ROUTES[which];
                // The stream has no end, and a claim may wait.
                if route.path == "/api/v1/stream" {
                    return Ok(());
                }
                let path = address(route, &part, &query);
                let who = if !with_credential {
                    As::Bearer(part.clone())
                } else if route.for_workers() {
                    As::Bearer(worker.clone())
                } else {
                    As::Admin
                };
                let got = kit.request(route.method, &path, &who, &[], &body);
                prop_assert!(
                    got.status != 500,
                    "{} {path}: {}",
                    route.method,
                    String::from_utf8_lossy(&got.body)
                );
                if !with_credential && !matches!(route.path, "/healthz" | "/readyz") {
                    prop_assert!(got.status >= 400, "{} {path} was let in", route.method);
                }
                Ok(())
            })
            .unwrap();
        if Instant::now() >= end {
            break;
        }
    }
    if !with_credential {
        assert_eq!(records(&kit), before);
    }
    // The server is still there.
    assert_eq!(kit.get("/api/v1/status").status, 200);
}

#[test]
fn fuzz_without_a_credential_nothing_changes() {
    run(false);
}

#[test]
fn fuzz_with_a_credential_nothing_breaks() {
    run(true);
}
