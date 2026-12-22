//! Keys: they go in, and nothing that comes out or is written holds them, except the store.

use crate::support::{As, Got, Kit, catalogue};
use domain::command::Report;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

const CANARY: &str = "canary-key-7f3a9c2e1b";

/// A stand-in provider that accepts the canary and says it back as the account's name.
fn provider() -> (wire::Server, String) {
    let server = wire::serve(
        wire::Listen::Tcp("127.0.0.1:0".parse().unwrap()),
        wire::Limits::default(),
        Arc::new(|request: wire::Request| {
            let key = request.headers.get("x-test-key").unwrap_or_default();
            if key.starts_with("canary-key") {
                let body = json!({ "login": key }).to_string();
                wire::Response::bytes(200, "application/json", body.into_bytes())
            } else {
                wire::Response::bytes(401, "application/json", "{}")
            }
        }),
    )
    .unwrap();
    let wire::Bound::Tcp(address) = server.address() else {
        panic!("the stand-in listens on loopback");
    };
    let url = format!("http://{address}/probe");
    (server, url)
}

fn put(kit: &Kit, name: &str, value: &str) -> Got {
    let path = format!("/api/v1/secrets/{name}");
    let headers = [("content-type", "text/plain")];
    kit.request("PUT", &path, &As::Admin, &headers, value.as_bytes())
}

fn listed(kit: &Kit, name: &str) -> Value {
    kit.get("/api/v1/secrets").ok()["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == name)
        .cloned()
        .unwrap_or(Value::Null)
}

const NAMES: [&str; 3] = [
    "runtime.scripted.api_key",
    "runtime.scripted.token",
    "forge.local.token",
];

#[test]
fn the_catalogue_offers_only_what_can_be_signed_in_to() {
    let mut kit = Kit::new();
    let all = providers::Catalogue::load().unwrap();
    kit.restart_api_using(providers::Catalogue::load().unwrap());
    let found = kit.get("/api/v1/catalogue").ok();
    for kind in ["runtime", "forge"] {
        let addable: Vec<&str> = all
            .options()
            .filter(|o| o.kind.as_str() == kind && !o.always_on())
            .map(|o| o.id.as_str())
            .collect();
        let offered = found[kind].as_array().unwrap();
        let ids: Vec<&str> = offered.iter().filter_map(|o| o["id"].as_str()).collect();
        assert!(!ids.is_empty(), "{kind}");
        assert_eq!(ids, addable, "{kind}");
        assert!(offered.iter().all(|o| o["mode"] != "none"), "{kind}");
    }
}

#[test]
fn secrets_are_listed_tested_and_removed_without_their_value() {
    let mut kit = Kit::new();
    let (_provider, url) = provider();
    std::fs::write(
        kit.dir.join("data/config.toml"),
        "[[runtime_account]]\nid = \"scripted\"\nruntime = \"scripted\"\nauth = \"api_key\"\napi_key = \"secret:runtime.scripted.api_key\"\n",
    )
    .unwrap();
    kit.restart_api_using(catalogue(&url));
    let missing = listed(&kit, "runtime.scripted.api_key");
    assert_eq!(missing["set"], false);
    let stored = put(&kit, "runtime.scripted.api_key", &format!("{CANARY}\n")).ok();
    assert_eq!(stored["set"], true);
    assert_eq!(stored["kind"], "runtime");
    assert_eq!(stored["label"], "Key for scripted");
    assert_eq!(stored["fingerprint"].as_str().unwrap().len(), 8);
    let tested = kit
        .post("/api/v1/secrets/runtime.scripted.api_key/test", &json!({}))
        .ok();
    assert_eq!(tested["ok"], true, "{tested}");
    assert!(!tested.to_string().contains(CANARY));
    assert_eq!(
        listed(&kit, "runtime.scripted.api_key")["last_tested"]["ok"],
        true
    );
    // A wrong value is refused before it is stored, and the old one stays.
    let refused = put(&kit, "runtime.scripted.api_key", "wrong-value-123");
    assert_eq!(
        (refused.status, refused.code().as_str()),
        (422, "key_refused")
    );
    assert_eq!(
        listed(&kit, "runtime.scripted.api_key")["fingerprint"],
        stored["fingerprint"]
    );
    // A new value forgets what was found about the old one.
    put(&kit, "runtime.scripted.api_key", "canary-key-another").ok();
    assert!(listed(&kit, "runtime.scripted.api_key")["last_tested"].is_null());
    let remove = |kit: &Kit| {
        kit.request(
            "DELETE",
            "/api/v1/secrets/runtime.scripted.api_key",
            &As::Admin,
            &[],
            b"",
        )
    };
    assert_eq!(remove(&kit).ok()["removed"], "runtime.scripted.api_key");
    assert_eq!(remove(&kit).status, 404);
    assert_eq!(listed(&kit, "runtime.scripted.api_key")["set"], false);
    assert_eq!(put(&kit, "plain-name", "value-123456").status, 400);
    assert_eq!(put(&kit, "runtime.a..b", "value-123456").status, 400);
    assert_eq!(put(&kit, "forge.local.token", "  ").status, 422);
}

fn holding(dir: &Path, needle: &[u8], found: &mut Vec<String>, seen: &mut usize) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            holding(&path, needle, found, seen);
        } else {
            *seen += 1;
            let bytes = std::fs::read(&path).unwrap();
            if bytes.windows(needle.len()).any(|w| w == needle) {
                found.push(path.display().to_string().replace('\\', "/"));
            }
        }
    }
}

/// Every route that only reads, with made-up ids where one is needed.
fn every_read(kit: &Kit, ids: &[(&str, &str)], answers: &mut Vec<u8>) {
    for route in api::routes::ROUTES {
        if route.method != "GET" || route.for_workers() || route.path.ends_with("/stream") {
            continue;
        }
        let mut path = route.path.to_string();
        for (name, value) in ids {
            path = path.replace(name, value);
        }
        answers.extend(kit.get(&path).body);
    }
}

/// The worker's whole protocol, with the canary in what it sends.
fn worker_sends(kit: &Kit, answers: &mut Vec<u8>) -> String {
    let token = kit.post("/api/v1/runners/tokens", &json!({})).ok()["token"]
        .as_str()
        .unwrap()
        .to_string();
    let token = As::Bearer(token);
    let mut send = |method: &str, path: &str, body: &[u8]| {
        let got = kit.request(method, path, &token, &[], body);
        answers.extend(&got.body);
        got
    };
    let join = json!({ "labels": ["linux", "docker"], "capacity": 4, "modes": ["container"],
        "version": env!("CARGO_PKG_VERSION"), "holds_credentials": false });
    let runner = send("POST", "/runner/v1/register", join.to_string().as_bytes()).ok()["runner"]
        .as_str()
        .unwrap()
        .to_string();
    let claim = json!({ "runner": runner, "wait_ms": 0 }).to_string();
    let mut work = Value::Null;
    for _ in 0..20 {
        kit.tick();
        let got = send("POST", "/runner/v1/claim", claim.as_bytes()).ok();
        if let Some(found) = got["assignments"].as_array().unwrap().first() {
            work = found.clone();
            break;
        }
    }
    let attempt = work["attempt"].as_str().unwrap().to_string();
    let log = format!("using {CANARY} now\n{CANARY}");
    send(
        "POST",
        &format!("/runner/v1/log?attempt={attempt}&offset=0"),
        log.as_bytes(),
    )
    .ok();
    let blob = send(
        "PUT",
        &format!("/runner/v1/blob?attempt={attempt}"),
        format!("out: {CANARY}").as_bytes(),
    )
    .ok()["hash"]
        .as_str()
        .unwrap()
        .to_string();
    let mut report = serde_json::to_value(Report::Agent(Box::new(crate::worker::agent_report(
        None, None,
    ))))
    .unwrap();
    report["agent"]["invalid"] = json!([format!("it printed {CANARY}")]);
    let report = json!({ "runner": runner, "attempt": attempt, "report": report, "files": [{ "name": "out", "blob": blob }] });
    send("POST", "/runner/v1/report", report.to_string().as_bytes()).ok();
    attempt
}

#[test]
fn secrets_a_canary_in_every_key_is_found_nowhere_but_the_store() {
    let mut kit = Kit::new();
    let (_provider, url) = provider();
    std::fs::write(
        kit.dir.join("data/config.toml"),
        "[instance]\nname = \"test\"\n\n[[runtime_account]]\nid = \"scripted\"\nruntime = \"scripted\"\nauth = \"api_key\"\napi_key = \"secret:runtime.scripted.api_key\"\n\n[[forge]]\nid = \"local\"\nkind = \"local\"\ntoken = \"secret:forge.local.token\"\n",
    )
    .unwrap();
    kit.restart_api_using(catalogue(&url));
    let mut answers = Vec::new();
    for name in NAMES {
        answers.extend(put(&kit, name, CANARY).body);
        let path = format!("/api/v1/secrets/{name}/test");
        answers.extend(kit.post(&path, &json!({})).body);
    }
    let project = kit.project();
    let ticket = kit.ticket(&project, "add a page");
    let attempt = worker_sends(&kit, &mut answers);
    for _ in 0..3 {
        kit.tick();
    }
    // A key written where a reference belongs is refused, and not said back.
    let version = kit.get("/api/v1/config").ok()["version"].clone();
    for key in ["forge.local.token", "runtime_account.scripted.api_key"] {
        let body = json!({ "version": version, "changes": { key: CANARY } }).to_string();
        let got = kit.request("PATCH", "/api/v1/config", &As::Admin, &[], body.as_bytes());
        assert_eq!(got.status, 422);
        answers.extend(got.body);
    }
    let body = json!({ "version": version, "changes": { "limits.max_parallel": 3 } }).to_string();
    answers.extend(
        kit.request("PATCH", "/api/v1/config", &As::Admin, &[], body.as_bytes())
            .body,
    );
    answers.extend(kit.post("/api/v1/backups", &json!({})).body);
    let ids = [("{id}", ticket["id"].as_str().unwrap()), ("{step}", "s-1")];
    every_read(&kit, &ids, &mut answers);
    let new = json!({ "project": project, "text": "Add a search box" });
    let draft = kit.post("/api/v1/drafts", &new).ok();
    answers.extend(
        kit.get(&format!("/api/v1/drafts/{}", draft["id"].as_str().unwrap()))
            .body,
    );
    let onboard = format!("/api/v1/projects/{project}/onboard");
    answers.extend(kit.post(&onboard, &json!({})).body);
    answers.extend(kit.get(&onboard).body);
    let drafted = format!("/api/v1/drafts/{}", draft["id"].as_str().unwrap());
    let change = json!({ "text": "Put it on every page" });
    answers.extend(kit.post(&format!("{drafted}/revise"), &change).body);
    answers.extend(kit.post(&format!("{drafted}/start"), &json!({})).body);
    let accept = format!("{onboard}/accept");
    answers.extend(kit.post(&accept, &json!({})).body);
    let gone = kit.request("DELETE", &drafted, &As::Admin, &[], b"");
    assert_eq!(gone.status, 200);
    answers.extend(gone.body);
    for run in kit.get("/api/v1/runs").ok()["items"].as_array().unwrap() {
        let path = format!("/api/v1/runs/{}/artifacts", run["id"].as_str().unwrap());
        answers.extend(kit.get(&path).body);
    }
    let log = format!("/api/v1/attempts/{attempt}/log");
    let kept = kit.get(&log).ok().to_string();
    assert!(kept.contains("[removed]"), "{kept}");
    answers.extend(kept.into_bytes());
    let mut stream = kit.open("/api/v1/stream", &As::Admin, &[("last-event-id", "0")]);
    answers.extend(stream.next_chunk().unwrap().unwrap());

    assert!(!contains(&answers, CANARY), "an answer holds the key");
    assert!(!kit.log.lock().unwrap().join("\n").contains(CANARY));
    let (mut found, mut seen) = (Vec::new(), 0);
    holding(&kit.dir, CANARY.as_bytes(), &mut found, &mut seen);
    found.sort();
    let store: Vec<String> = {
        let mut names: Vec<String> = NAMES
            .iter()
            .map(|n| {
                kit.dir
                    .join("data/secrets")
                    .join(n)
                    .display()
                    .to_string()
                    .replace('\\', "/")
            })
            .collect();
        names.sort();
        names
    };
    // The store itself holds them, which also shows that the search finds what is there.
    assert_eq!(found, store);
    assert!(seen > 12, "only {seen} files were searched");
    assert!(kit.dir.join("data/db").is_dir() && kit.dir.join("data/backups").is_dir());
}

fn contains(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}
