//! What someone on the same computer could try, and what a careless moment could leave behind.

use crate::support::{As, Kit};
use crate::worker::{Worker, implemented, play};
use api::TokenRole;
use domain::command::Command;
use domain::policy::MergeMode;
use domain::time::Span;
use serde_json::{Value, json};
use std::path::Path;

fn logged(kit: &Kit) -> String {
    kit.log.lock().unwrap().join("\n")
}

/// The files under `dir` that hold `text`, the key store left out.
fn holding(dir: &Path, text: &[u8], found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_dir() {
            if entry.file_name() != "secrets" {
                holding(&path, text, found);
            }
        } else if std::fs::read(&path)
            .unwrap()
            .windows(text.len())
            .any(|w| w == text)
        {
            found.push(path.display().to_string());
        }
    }
}

fn put_key(kit: &Kit, name: &str, value: &str) -> u16 {
    let path = format!("/api/v1/secrets/{name}");
    kit.request("PUT", &path, &As::Admin, &[], value.as_bytes())
        .status
}

/// A claimed attempt and its worker.
fn working(kit: &Kit) -> (Worker<'_>, String) {
    let project = kit.project();
    kit.ticket(&project, "add a page");
    // A stored key is tried before the first work that uses it.
    kit.engine.poll_meters();
    let worker = Worker::join(kit);
    let attempt = worker.next()["attempt"].as_str().unwrap().to_string();
    (worker, attempt)
}

fn kept_log(kit: &Kit, attempt: &str) -> String {
    let path = format!("/api/v1/attempts/{attempt}/log");
    kit.get(&path).ok()["text"].as_str().unwrap().to_string()
}

#[test]
fn a_key_typed_where_its_name_belongs_is_not_logged() {
    let kit = Kit::new();
    let typed = "sk-canary-typed-as-a-name-1";
    put_key(&kit, typed, "x");
    kit.post(&format!("/api/v1/secrets/{typed}/test"), &json!({}));
    let path = format!("/api/v1/secrets/{typed}");
    kit.request("DELETE", &path, &As::Admin, &[], b"");
    assert!(!logged(&kit).contains(typed), "{}", logged(&kit));
}

#[test]
fn a_key_that_was_replaced_or_removed_is_still_kept_out_of_logs() {
    let kit = Kit::new();
    let (worker, attempt) = working(&kit);
    let (old, gone) = ("canary-old-value-001", "canary-gone-value-002");
    assert_eq!(put_key(&kit, "forge.local.token", old), 200);
    assert_eq!(
        put_key(&kit, "forge.local.token", "canary-new-value-003"),
        200
    );
    assert_eq!(put_key(&kit, "forge.other.token", gone), 200);
    let path = "/api/v1/secrets/forge.other.token";
    kit.request("DELETE", path, &As::Admin, &[], b"").ok();
    // A step that was already running still holds the values it was given.
    worker
        .log(&attempt, 0, format!("a {old} b {gone} c\n").as_bytes())
        .ok();
    assert_eq!(kept_log(&kit, &attempt), "a [removed] b [removed] c\n");
}

#[test]
fn a_key_the_settings_keep_in_a_file_or_a_variable_is_kept_out_of_logs() {
    let mut kit = Kit::new();
    kit.restart_api_with(vec![(
        "OWN_KEY".to_string(),
        "canary-from-env-004".to_string(),
    )]);
    let (worker, attempt) = working(&kit);
    let file = kit.dir.join("outside/key");
    std::fs::write(&file, "canary-from-file-005\n").unwrap();
    // Written after the start, as a hand edit is.
    let text = format!(
        "[instance]\nname = \"test\"\n\n[[forge]]\nid = \"a\"\nkind = \"local\"\ntoken = \"env:OWN_KEY\"\n\n[[forge]]\nid = \"b\"\nkind = \"local\"\ntoken = \"file:{}\"\n",
        file.display()
    );
    std::fs::write(kit.dir.join("data/config.toml"), text).unwrap();
    let line = b"a canary-from-env-004 b canary-from-file-005 c\n";
    worker.log(&attempt, 0, line).ok();
    assert_eq!(kept_log(&kit, &attempt), "a [removed] b [removed] c\n");
}

#[test]
fn a_key_in_the_name_of_a_reported_file_is_not_kept() {
    let kit = Kit::new();
    let key = "canary-in-a-file-name-006";
    assert_eq!(put_key(&kit, "forge.local.token", key), 200);
    let (worker, attempt) = working(&kit);
    let blob = kit
        .request(
            "PUT",
            &format!("/runner/v1/blob?attempt={attempt}"),
            &worker.token,
            &[],
            b"a file",
        )
        .ok()["hash"]
        .clone();
    let report = json!({ "runner": worker.id, "attempt": attempt, "report": implemented(),
        "files": [{ "name": format!("{key}.txt"), "blob": blob }] });
    assert_eq!(
        worker.post("/runner/v1/report", &report).ok()["accepted"],
        true
    );
    let mut found = Vec::new();
    holding(&kit.dir.join("data"), key.as_bytes(), &mut found);
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn a_token_that_no_worker_registered_with_stores_nothing() {
    let kit = Kit::new();
    let token = kit.api().issue_token(TokenRole::Runner, None).unwrap();
    let got = kit.request("PUT", "/runner/v1/blob", &As::Bearer(token), &[], b"big");
    assert_eq!(got.status, 403);
}

#[test]
fn one_token_is_one_worker_however_many_ask_at_once() {
    let kit = Kit::new();
    for _ in 0..5 {
        let token = kit.api().issue_token(TokenRole::Runner, None).unwrap();
        let token = As::Bearer(token);
        let start = std::sync::Barrier::new(8);
        let names: std::collections::BTreeSet<String> = std::thread::scope(|scope| {
            let asking: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        let body = concat!(
    r#"{"labels":[],"capacity":1,"modes":["native"],"holds_credentials":false,"version":""#,
    env!("CARGO_PKG_VERSION"),
    r#""}"#
)
.as_bytes();
                        start.wait();
                        kit.request("POST", "/runner/v1/register", &token, &[], body)
                            .ok()["runner"]
                            .to_string()
                    })
                })
                .collect();
            asking.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(names.len(), 1, "{names:?}");
    }
}

#[test]
fn a_report_refused_for_a_missing_file_can_be_sent_again() {
    let kit = Kit::new();
    let (worker, attempt) = working(&kit);
    let hash = domain::types::sha256_hex(b"the file");
    let body = json!({ "runner": worker.id, "attempt": attempt, "report": implemented(),
        "files": [{ "name": "out", "blob": hash }] })
    .to_string();
    let send = || {
        let key = [("idempotency-key", "report-1")];
        let path = "/runner/v1/report";
        kit.request("POST", path, &worker.token, &key, body.as_bytes())
            .ok()
    };
    assert_eq!(send()["code"], "blob_missing");
    let path = format!("/runner/v1/blob?attempt={attempt}");
    kit.request("PUT", &path, &worker.token, &[], b"the file")
        .ok();
    assert_eq!(send()["accepted"], true);
}

#[test]
fn a_new_admin_key_ends_the_one_before_it() {
    let kit = Kit::new();
    let next = kit.api().issue_token(TokenRole::Admin, None).unwrap();
    assert_eq!(kit.get("/api/v1/status").status, 401);
    let next = As::Bearer(next);
    assert_eq!(
        kit.request("GET", "/api/v1/status", &next, &[], b"").status,
        200
    );
}

#[test]
fn a_worker_token_nobody_used_is_forgotten() {
    let kit = Kit::new();
    let count = || {
        let text = std::fs::read_to_string(kit.dir.join("data/api-auth.json")).unwrap();
        let saved: Value = serde_json::from_str(&text).unwrap();
        saved["tokens"].as_array().unwrap().len()
    };
    let before = count();
    for _ in 0..3 {
        kit.post("/api/v1/runners/tokens", &json!({})).ok();
        kit.advance(Span::from_hours(2));
    }
    assert_eq!(count(), before + 1);
}

#[test]
fn the_end_of_the_activity_list_has_no_next_page() {
    let kit = Kit::new();
    kit.project();
    let page = kit.get("/api/v1/activity?after=1").ok();
    assert_eq!(page["items"], json!([]));
    assert_eq!(page["next"], Value::Null);
}

#[test]
fn a_note_that_does_not_fit_leaves_the_approval_waiting() {
    let kit = Kit::new();
    let project = kit.project();
    let policy = domain::policy::Policy {
        merge: MergeMode::Approval,
        ..domain::policy::Policy::default()
    };
    kit.submit(Command::SetPolicy(Box::new(policy)));
    let body = json!({ "project": project, "title": "add a page", "body": "x".repeat(32 * 1024 - 100),
        "effort": "standard", "criteria": [{ "kind": "command", "run": "true", "says": "ok" }] });
    kit.post("/api/v1/tickets", &body).ok();
    let worker = Worker::join(&kit);
    let waiting = || kit.get("/api/v1/needs-you").ok()["items"][0].clone();
    play(&worker, || waiting()["kind"] == "approval");
    let path = format!(
        "/api/v1/approvals/{}/decide",
        waiting()["step"].as_str().unwrap()
    );
    let got = kit.post(
        &path,
        &json!({ "approved": false, "note": "y".repeat(200) }),
    );
    assert_eq!(got.status, 413);
    assert_eq!(waiting()["kind"], "approval");
}

#[test]
fn a_folder_that_holds_the_records_is_not_a_project() {
    let mut kit = Kit::new();
    kit.restart_api_under(vec![kit.dir.clone()]);
    std::fs::create_dir_all(kit.dir.join("data/secrets")).unwrap();
    for folder in [
        kit.dir.clone(),
        kit.dir.join("data"),
        kit.dir.join("data/secrets"),
    ] {
        let body = json!({ "source": { "kind": "folder", "path": folder.display().to_string() } });
        let got = kit.post("/api/v1/projects", &body);
        assert_eq!(got.status, 403, "{}", folder.display());
    }
}

#[test]
fn what_is_left_of_an_ended_attempts_log_is_written_at_the_next_heartbeat() {
    let kit = Kit::new();
    let (worker, attempt) = working(&kit);
    worker.log(&attempt, 0, b"half a line").ok();
    // The attempt ends by a way that is not this worker's report over the interface.
    kit.submit(Command::RunnerReport {
        runner: domain::types::RunnerId::parse(&worker.id).unwrap(),
        attempt: domain::types::AttemptId::parse(&attempt).unwrap(),
        report: Box::new(serde_json::from_value(implemented()).unwrap()),
    });
    let beat = json!({ "runner": worker.id, "running": [], "progress": [] });
    worker.post("/runner/v1/heartbeat", &beat).ok();
    let file = kit.dir.join(format!("data/logs/{attempt}.log"));
    assert_eq!(
        std::fs::read_to_string(file).unwrap_or_default(),
        "half a line"
    );
}
