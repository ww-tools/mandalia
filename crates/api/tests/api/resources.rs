//! Each resource: the happy path and each refusal.

use crate::support::{As, Kit};
use domain::command::Command;
use domain::manifest::ManifestFound;
use domain::names;
use domain::time::Span;
use domain::types::{CommitSha, ProjectId};
use serde_json::{Value, json};
use std::io::{Read, Write};

fn refused(got: &crate::support::Got, status: u16, code: &str) {
    assert_eq!(
        (got.status, got.code().as_str()),
        (status, code),
        "{}",
        String::from_utf8_lossy(&got.body)
    );
    let message = got.json()["message"].as_str().unwrap().to_string();
    assert!(!message.is_empty() && !message.contains('\n'), "{message}");
}

fn items(value: &Value) -> &Vec<Value> {
    value["items"].as_array().unwrap()
}

#[test]
fn health_status_about_roles_and_parity() {
    let kit = Kit::new();
    assert_eq!(
        kit.request("GET", "/healthz", &As::Nobody, &[], b"").ok()["ok"],
        true
    );
    refused(
        &kit.request("GET", "/readyz", &As::Nobody, &[], b""),
        503,
        "kernel_not_ready",
    );
    kit.tick();
    assert_eq!(
        kit.request("GET", "/readyz", &As::Nobody, &[], b"").status,
        200
    );
    kit.advance(Span::from_secs(3600));
    refused(
        &kit.request("GET", "/readyz", &As::Nobody, &[], b""),
        503,
        "kernel_not_ready",
    );

    let status = kit.get("/api/v1/status").ok();
    assert_eq!(status["instance"]["name"], "test");
    assert_eq!(status["paused"], false);
    assert_eq!(status["counts"]["needs_you"], 0);
    let about = kit.get("/api/v1/about").ok();
    assert_eq!(about["version"], names::VERSION);
    assert_eq!(about["flags"]["native"], true);
    let roles = kit.get("/api/v1/roles").ok();
    assert_eq!(items(&roles).len(), 6, "{roles}");
    assert!(
        items(&roles).iter().all(|r| r["model"].is_string()),
        "{roles}"
    );
    let parity = kit.get("/api/v1/parity").ok();
    assert!(
        parity["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["control"] == "app.pause")
    );
    for path in [
        "/api/v1/metrics",
        "/api/v1/runs",
        "/api/v1/incidents",
        "/api/v1/runners",
        "/api/v1/needs-you",
    ] {
        assert_eq!(kit.get(path).status, 200, "{path}");
    }
}

#[test]
fn projects_are_added_and_read() {
    let kit = Kit::new();
    let id = kit.project();
    let one = kit.get(&format!("/api/v1/projects/{id}")).ok();
    assert_eq!(
        (one["key"].as_str(), one["has_checks"].as_bool()),
        (Some("APP"), Some(true))
    );
    assert_eq!(one["source"]["kind"], "folder");
    let again = json!({ "source": { "kind": "folder", "path": kit.folder("demo") } });
    refused(&kit.post("/api/v1/projects", &again), 409, "project_exists");
    let address = json!({ "source": { "kind": "address", "url": "https://example.test/team/shop.git" }, "name": "Shop" });
    assert_eq!(
        kit.post("/api/v1/projects", &address).ok()["source"]["kind"],
        "address"
    );
    assert_eq!(items(&kit.get("/api/v1/projects").ok()).len(), 2);

    let outside = json!({ "source": { "kind": "folder", "path": kit.dir.join("outside").display().to_string() } });
    refused(
        &kit.post("/api/v1/projects", &outside),
        403,
        "folder_not_allowed",
    );
    let missing = json!({ "source": { "kind": "folder", "path": "/no/such/folder" } });
    refused(
        &kit.post("/api/v1/projects", &missing),
        404,
        "folder_missing",
    );
    for url in [
        "file:///etc",
        "https://name:word@example.test/x.git",
        "-oProxyCommand=x",
        "not an address",
    ] {
        let body = json!({ "source": { "kind": "address", "url": url } });
        refused(
            &kit.post("/api/v1/projects", &body),
            422,
            "address_unreachable",
        );
    }
    let starter = json!({ "source": { "kind": "starter", "starter": "web" } });
    refused(
        &kit.post("/api/v1/projects", &starter),
        422,
        "validation_failed",
    );
    refused(&kit.get("/api/v1/projects/nothing"), 404, "not_found");
    refused(&kit.get("/api/v1/projects/No%20Such"), 400, "bad_request");
}

#[test]
fn what_the_settings_file_holds_that_is_not_understood_is_said_on_the_project() {
    let kit = Kit::new();
    let id = kit.project();
    kit.submit(Command::ManifestRead {
        project: ProjectId::parse(&id).unwrap(),
        commit: CommitSha::parse(&"a".repeat(40)).unwrap(),
        found: ManifestFound::parse(b"key = \"APP\"\nsurprise = 1\n"),
    });
    let one = kit.get(&format!("/api/v1/projects/{id}")).ok();
    assert_eq!(one["warnings"], json!(["surprise: unknown key, ignored"]));
}

#[test]
fn folders_are_listed_only_inside_the_roots() {
    let kit = Kit::new();
    let top = kit.get("/api/v1/folders").ok();
    assert_eq!(top["parent"], Value::Null);
    let root = top["roots"][0]["path"].as_str().unwrap().to_string();
    let inside = kit.get(&format!("/api/v1/folders?path={root}")).ok();
    let names: Vec<&str> = inside["folders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["demo", "plain"]);
    assert_eq!(inside["parent"], Value::Null);
    let outside = kit.dir.join("outside").display().to_string();
    refused(
        &kit.get(&format!("/api/v1/folders?path={outside}")),
        403,
        "folder_not_allowed",
    );
    refused(
        &kit.get(&format!("/api/v1/folders?path={root}/..")),
        403,
        "folder_not_allowed",
    );
    refused(
        &kit.get("/api/v1/folders?path=/no/such"),
        404,
        "folder_missing",
    );
    refused(&kit.get("/api/v1/folders?other=1"), 400, "bad_request");
}

#[test]
fn the_project_setup_is_read_and_a_save_files_a_request() {
    let kit = Kit::new();
    let id = kit.project();
    let path = format!("/api/v1/projects/{id}/manifest");
    let read = kit.get(&path).ok();
    let text = read["text"].as_str().unwrap().replace(
        "run = \"true\"\n\n[[service]]",
        "run = \"make\"\n\n[[service]]",
    );
    let save = json!({ "text": text, "version": read["version"] });
    let ticket = kit.post(&path, &save).ok();
    assert_eq!(ticket["project"], id.as_str());
    refused(
        &kit.post(&path, &json!({ "text": text, "version": 1 })),
        409,
        "config_changed",
    );
    let broken = json!({ "text": "schema = ", "version": read["version"] });
    refused(&kit.post(&path, &broken), 422, "validation_failed");
    let renamed = json!({ "text": text.replace("key = \"APP\"", "key = \"ZZ\""), "version": read["version"] });
    refused(&kit.post(&path, &renamed), 422, "validation_failed");
}

#[test]
fn requests_are_filed_listed_cancelled_and_refused() {
    let kit = Kit::new();
    let project = kit.project();
    let ticket = kit.ticket(&project, "add a page");
    let id = ticket["id"].as_str().unwrap();
    assert_eq!(
        (ticket["stage"].as_str(), ticket["column"].as_str()),
        (Some("asked"), Some("asked"))
    );
    let detail = kit.get(&format!("/api/v1/tickets/{id}")).ok();
    assert_eq!(detail["criteria"][0]["result"]["state"], "not_run");
    // web/src/api/types.ts UndoState: a field that does not apply is absent, because the
    // page asks which fields there are.
    assert_eq!(
        detail["undo"],
        json!({ "available": false, "reason": "Only published work can be taken back." })
    );
    assert!(!detail["timeline"].as_array().unwrap().is_empty());

    let same = json!({ "project": project, "title": "add a page", "body": "Please add a page.", "effort": "standard",
        "criteria": [{ "kind": "command", "run": "test -f add-a-page", "says": "add a page" }] });
    let duplicate = kit.post("/api/v1/tickets", &same);
    refused(&duplicate, 409, "duplicate_request");
    assert_eq!(duplicate.json()["ticket"], id);
    let vague = json!({ "project": project, "title": "something", "body": "", "effort": "small" });
    let not_ready = kit.post("/api/v1/tickets", &vague);
    refused(&not_ready, 422, "validation_failed");
    assert!(not_ready.json()["problems"][0]["key"].is_string());
    refused(
        &kit.post(
            "/api/v1/tickets",
            &json!({ "project": "none", "title": "t", "body": "", "effort": "small" }),
        ),
        404,
        "not_found",
    );
    refused(
        &kit.post(
            "/api/v1/tickets",
            &json!({ "project": project, "title": "t", "body": "", "effort": "huge" }),
        ),
        400,
        "bad_request",
    );

    refused(
        &kit.post(&format!("/api/v1/tickets/{id}/restart"), &json!({})),
        409,
        "conflict",
    );
    refused(
        &kit.post(&format!("/api/v1/tickets/{id}/undo"), &json!({})),
        409,
        "conflict",
    );
    let cancelled = kit
        .post(&format!("/api/v1/tickets/{id}/cancel"), &json!({}))
        .ok();
    assert_eq!(cancelled["ticket"]["stage"], "cancelled");
    refused(
        &kit.post("/api/v1/tickets/APP-99/cancel", &json!({})),
        404,
        "not_found",
    );
    refused(&kit.get("/api/v1/tickets/nonsense"), 400, "bad_request");

    let all = kit
        .get(&format!(
            "/api/v1/tickets?project={project}&state=cancelled&needs_human=false"
        ))
        .ok();
    assert_eq!(items(&all).len(), 1);
    for query in [
        "state=odd",
        "needs_human=yes",
        "project=A%20B",
        "limit=0",
        "limit=501",
        "surprise=1",
        "limit=1&limit=2",
    ] {
        refused(
            &kit.get(&format!("/api/v1/tickets?{query}")),
            400,
            "bad_request",
        );
    }
}

#[test]
fn lists_page_to_their_end() {
    let kit = Kit::new();
    let project = kit.project();
    for title in ["one thing", "another matter", "third item"] {
        kit.ticket(&project, title);
        kit.advance(Span::from_secs(1));
    }
    let first = kit.get("/api/v1/tickets?limit=2").ok();
    assert_eq!(items(&first).len(), 2);
    assert_eq!(items(&first)[0]["title"], "third item");
    let next = first["next"].as_str().unwrap();
    let second = kit
        .get(&format!("/api/v1/tickets?limit=2&after={next}"))
        .ok();
    assert_eq!((items(&second).len(), second["next"].is_null()), (1, true));

    let mut after = String::new();
    let mut seen = Vec::new();
    loop {
        let page = kit.get(&format!("/api/v1/activity?limit=2{after}")).ok();
        seen.extend(items(&page).iter().map(|l| l["seq"].as_u64().unwrap()));
        let Some(next) = page["next"].as_str() else {
            break;
        };
        after = format!("&after={next}");
    }
    assert!(
        seen.len() >= 4 && seen.windows(2).all(|w| w[0] > w[1]),
        "{seen:?}"
    );
    let mine = kit.get("/api/v1/activity?ticket=APP-1").ok();
    assert!(items(&mine).iter().all(|l| l["ticket"] == "APP-1") && !items(&mine).is_empty());
    let nobody = kit.get("/api/v1/activity?project=nothing").ok();
    assert!(items(&nobody).is_empty());
}

#[test]
fn a_repeat_gets_the_first_answer_and_a_reused_number_is_refused() {
    let mut kit = Kit::new();
    let project = kit.project();
    let body = json!({ "project": project, "title": "add a page", "body": "Please.", "effort": "small",
        "criteria": [{ "kind": "command", "run": "true", "says": "it is there" }] });
    let send = |kit: &Kit, body: &Value| {
        kit.request(
            "POST",
            "/api/v1/tickets",
            &As::Admin,
            &[("idempotency-key", "key-1")],
            body.to_string().as_bytes(),
        )
    };
    let first = send(&kit, &body);
    let again = send(&kit, &body);
    assert_eq!((first.status, &first.body), (again.status, &again.body));
    let other = json!({ "project": project, "title": "else", "body": "", "effort": "small",
        "criteria": [{ "kind": "command", "run": "true", "says": "x" }] });
    refused(&send(&kit, &other), 409, "conflict");
    // After a restart the kernel still knows the number.
    kit.restart_api();
    assert_eq!(send(&kit, &body).ok()["id"], first.ok()["id"]);
    refused(&send(&kit, &other), 409, "conflict");
    assert_eq!(items(&kit.get("/api/v1/tickets").ok()).len(), 1);
    let long = "k".repeat(129);
    let bad = kit.request(
        "POST",
        "/api/v1/pause",
        &As::Admin,
        &[("idempotency-key", &long)],
        b"",
    );
    refused(&bad, 400, "bad_request");
}

#[test]
fn questions_and_to_dos_are_answered() {
    let kit = Kit::new();
    let project = kit.project();
    let id = domain::types::ProjectId::parse(&project).unwrap();
    let mut question = domain::command::NewTicket::change(id.clone(), "Which colour", vec![]);
    question.kind = domain::command::NewKind::Question {
        options: vec!["red".to_string(), "blue".to_string()],
        recommended: 1,
        deadline: None,
        reversible: true,
        asked_by: None,
    };
    let mut todo = domain::command::NewTicket::change(id, "Buy a domain name", vec![]);
    todo.kind = domain::command::NewKind::Todo;
    todo.assignee = domain::model::ticket::Assignee::Human;
    kit.submit(Command::CreateTicket(Box::new(question)));
    kit.submit(Command::CreateTicket(Box::new(todo)));
    let waiting = kit.get("/api/v1/needs-you").ok();
    assert_eq!(items(&waiting).len(), 2, "{waiting}");
    let ask = items(&waiting)
        .iter()
        .find(|i| i["kind"] == "question")
        .unwrap();
    assert_eq!(ask["buttons"][1]["recommended"], true);
    let todo = items(&waiting)
        .iter()
        .find(|i| i["kind"] == "todo")
        .unwrap();
    let answer = |ticket: &Value, option: &str| {
        let path = format!(
            "/api/v1/questions/{}/answer",
            ticket["id"].as_str().unwrap()
        );
        kit.post(&path, &json!({ "option": option }))
    };
    refused(&answer(ask, "7"), 400, "bad_request");
    refused(&answer(ask, "blue"), 400, "bad_request");
    assert_eq!(answer(ask, "0").ok()["answered"], ask["id"]);
    refused(&answer(ask, "0"), 409, "conflict");
    refused(&answer(todo, "done"), 409, "conflict");
    assert_eq!(answer(todo, "skip").status, 200);
    assert!(items(&kit.get("/api/v1/needs-you").ok()).is_empty());
    refused(
        &kit.post("/api/v1/questions/APP-50/answer", &json!({ "option": "0" })),
        404,
        "not_found",
    );
    refused(
        &kit.post(
            "/api/v1/approvals/s-99/decide",
            &json!({ "approved": true }),
        ),
        404,
        "not_found",
    );
    refused(
        &kit.post("/api/v1/approvals/odd/decide", &json!({ "approved": true })),
        400,
        "bad_request",
    );
}

// web/CONTRACT.md note 9: at most 500, and the interface asks for that many.
#[test]
fn a_list_takes_as_many_as_the_interface_asks_for() {
    let kit = Kit::new();
    for list in [
        "tickets",
        "needs-you",
        "runs",
        "services",
        "schedules",
        "incidents",
        "runners",
        "secrets",
        "projects",
        "activity",
    ] {
        let got = kit.get(&format!("/api/v1/{list}?limit=500"));
        assert_eq!(got.status, 200, "{list}: {}", got.json());
        refused(
            &kit.get(&format!("/api/v1/{list}?limit=501")),
            400,
            "bad_request",
        );
    }
}

#[test]
fn what_waits_for_you_can_be_asked_for_one_project() {
    let kit = Kit::new();
    let project = kit.project();
    let mut todo = domain::command::NewTicket::change(
        domain::types::ProjectId::parse(&project).unwrap(),
        "Buy a domain name",
        vec![],
    );
    todo.kind = domain::command::NewKind::Todo;
    todo.assignee = domain::model::ticket::Assignee::Human;
    kit.submit(Command::CreateTicket(Box::new(todo)));
    let of = |id: &str| {
        kit.get(&format!("/api/v1/needs-you?project={id}&limit=200"))
            .ok()
    };
    assert_eq!(items(&of(&project)).len(), 1);
    assert!(items(&of("another")).is_empty());
    refused(
        &kit.get("/api/v1/needs-you?project=A%20B"),
        400,
        "bad_request",
    );
}

#[test]
fn pause_services_schedules_and_steps() {
    let kit = Kit::new();
    let project = kit.project();
    assert_eq!(kit.post("/api/v1/pause", &json!({})).ok()["paused"], true);
    assert_eq!(kit.post("/api/v1/resume", &json!({})).ok()["paused"], false);
    kit.tick();
    let services = kit.get("/api/v1/services").ok();
    assert_eq!(items(&services).len(), 1, "{services}");
    let service = items(&services)[0]["id"].as_str().unwrap();
    let on = kit
        .post(&format!("/api/v1/services/{service}/enable"), &json!({}))
        .ok();
    assert_eq!(on["enabled"], true);
    let off = kit
        .post(&format!("/api/v1/services/{service}/disable"), &json!({}))
        .ok();
    assert_eq!(off["enabled"], false);
    refused(
        &kit.post("/api/v1/services/none/enable", &json!({})),
        404,
        "not_found",
    );

    let schedules = kit.get("/api/v1/schedules").ok();
    let schedule = items(&schedules)[0]["id"].as_str().unwrap();
    assert_eq!(items(&schedules)[0]["when"], "Every day at 03:00 (UTC)");
    let off = kit
        .post(&format!("/api/v1/schedules/{schedule}/disable"), &json!({}))
        .ok();
    assert_eq!(off["enabled"], false);
    let on = kit
        .post(&format!("/api/v1/schedules/{schedule}/enable"), &json!({}))
        .ok();
    assert_eq!(on["enabled"], true);
    let run = kit
        .post(&format!("/api/v1/schedules/{schedule}/run"), &json!({}))
        .ok();
    assert_eq!(run["pipeline"], "scan");
    refused(
        &kit.post("/api/v1/schedules/none/run", &json!({})),
        404,
        "not_found",
    );

    let started = kit
        .post(
            &format!("/api/v1/projects/{project}/pipelines/scan/start"),
            &json!({}),
        )
        .ok();
    let detail = kit
        .get(&format!("/api/v1/runs/{}", started["id"].as_str().unwrap()))
        .ok();
    assert_eq!(detail["steps"][0]["executor"], "command");
    refused(
        &kit.post(
            &format!("/api/v1/projects/{project}/pipelines/none/start"),
            &json!({}),
        ),
        404,
        "not_found",
    );
    let inputs = json!({ "inputs": { "a": "b" } });
    refused(
        &kit.post(
            &format!("/api/v1/projects/{project}/pipelines/scan/start"),
            &inputs,
        ),
        400,
        "bad_request",
    );
    refused(&kit.get("/api/v1/runs/r-999"), 404, "not_found");
    refused(&kit.get("/api/v1/attempts/a-999"), 404, "not_found");
    refused(&kit.get("/api/v1/attempts/a-999/log"), 404, "not_found");
    refused(
        &kit.get(&format!("/api/v1/blobs/{}", "0".repeat(64))),
        404,
        "not_found",
    );
    refused(&kit.get("/api/v1/blobs/zz"), 400, "bad_request");
    refused(
        &kit.post("/api/v1/incidents/i-999/clear", &json!({})),
        404,
        "not_found",
    );
    refused(&kit.get("/api/v1/incidents/i-999/replay"), 404, "not_found");
}

#[test]
fn a_problem_is_shown_replayed_and_cleared() {
    let kit = Kit::new();
    kit.project();
    kit.tick();
    kit.submit(Command::RecordIncident(Box::new(
        domain::command::NewIncident {
            kind: domain::model::infra::IncidentKind::Stall,
            fingerprint: "test".to_string(),
            summary: "Something stopped.".to_string(),
            detail: "A detail.".to_string(),
            subjects: vec![],
            ticks: Some(domain::model::infra::ReplayRange {
                from_tick: 0,
                to_tick: 100,
            }),
        },
    )));
    let list = kit.get("/api/v1/incidents").ok();
    let incident = &items(&list)[0];
    assert_eq!(
        (
            incident["status"]["state"].as_str(),
            incident["replayable"].as_bool()
        ),
        (Some("open"), Some(true))
    );
    assert_eq!(
        kit.get("/api/v1/status").ok()["banners"][0]["kind"],
        "problem"
    );
    let id = incident["id"].as_str().unwrap();
    let replay = kit.get(&format!("/api/v1/incidents/{id}/replay")).ok();
    assert!(!replay["steps"].as_array().unwrap().is_empty(), "{replay}");
    let cleared = kit
        .post(&format!("/api/v1/incidents/{id}/clear"), &json!({}))
        .ok();
    assert_eq!(cleared["status"]["by"], "you");
}

#[test]
fn bodies_are_read_strictly() {
    let kit = Kit::new();
    let project = kit.project();
    let path = "/api/v1/tickets";
    let send = |body: &[u8]| kit.request("POST", path, &As::Admin, &[], body);
    for body in [
        &b"not json"[..],
        b"[\"a\",\"b\",\"c\",\"d\"]",
        b"{}",
        b"{\"project\":1}",
        br#"{"project":"demo","title":"t","body":"b","effort":"small","extra":1}"#,
        br#"{"project":"demo","title":"t","title":"u","body":"b","effort":"small"}"#,
        br#"{"project":"demo","title":"t","body":"b","effort":"small","criteria":[{"kind":"command","run":"x","more":1}]}"#,
    ] {
        refused(&send(body), 400, "bad_request");
    }
    let big =
        json!({ "project": project, "title": "t", "body": "x".repeat(40_000), "effort": "small" });
    assert_eq!(send(big.to_string().as_bytes()).status, 413);
    // Only the length is announced: the answer comes before any of it is sent.
    let mut raw = std::net::TcpStream::connect(("127.0.0.1", kit.port())).unwrap();
    let head = format!(
        "POST {path} HTTP/1.1\r\nhost: 127.0.0.1\r\nauthorization: Bearer {}\r\ncontent-length: 2097152\r\n\r\n",
        kit.admin
    );
    raw.write_all(head.as_bytes()).unwrap();
    let mut answer = [0_u8; 12];
    raw.read_exact(&mut answer).unwrap();
    assert_eq!(&answer, b"HTTP/1.1 413");
    refused(
        &kit.request("POST", "/api/v1/pause", &As::Admin, &[], b"{\"a\":1}"),
        400,
        "bad_request",
    );
    refused(
        &kit.request("DELETE", "/api/v1/status", &As::Admin, &[], b""),
        405,
        "bad_request",
    );
}

#[test]
fn every_answer_matches_the_described_shape() {
    let kit = Kit::new();
    let project = kit.project();
    let ticket = kit.ticket(&project, "add a page");
    kit.tick();
    let document = api::openapi_document();
    let id = ticket["id"].as_str().unwrap();
    let gets = [
        ("/api/v1/status", "/api/v1/status".to_string()),
        ("/api/v1/projects", "/api/v1/projects".to_string()),
        ("/api/v1/tickets", "/api/v1/tickets".to_string()),
        ("/api/v1/tickets/{id}", format!("/api/v1/tickets/{id}")),
        (
            "/api/v1/projects/{id}/manifest",
            format!("/api/v1/projects/{project}/manifest"),
        ),
        ("/api/v1/activity", "/api/v1/activity".to_string()),
        ("/api/v1/services", "/api/v1/services".to_string()),
        ("/api/v1/schedules", "/api/v1/schedules".to_string()),
        ("/api/v1/metrics", "/api/v1/metrics".to_string()),
        ("/api/v1/runs", "/api/v1/runs".to_string()),
        ("/api/v1/roles", "/api/v1/roles".to_string()),
        ("/api/v1/about", "/api/v1/about".to_string()),
        ("/api/v1/folders", "/api/v1/folders".to_string()),
    ];
    for (route, path) in gets {
        let schema = &document["paths"][route]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"];
        check(&document, schema, &kit.get(&path).ok(), route);
    }
}

/// A small check of the parts of JSON Schema the description uses.
fn check(document: &Value, schema: &Value, value: &Value, at: &str) {
    if let Some(name) = schema["$ref"].as_str() {
        let pointer = name.strip_prefix('#').unwrap();
        return check(document, document.pointer(pointer).unwrap(), value, at);
    }
    if let Some(any) = schema["anyOf"].as_array() {
        if !value.is_null() {
            check(document, &any[0], value, at);
        }
        return;
    }
    match schema["type"].as_str() {
        Some("object") => {
            let object = value
                .as_object()
                .unwrap_or_else(|| panic!("{at}: not an object: {value}"));
            for name in schema["required"].as_array().into_iter().flatten() {
                assert!(
                    object.contains_key(name.as_str().unwrap()),
                    "{at}: {name} is missing"
                );
            }
            for (name, inner) in object {
                let described = schema["properties"]
                    .get(name)
                    .or_else(|| schema.get("additionalProperties"));
                let described = described.filter(|d| d.as_bool() != Some(false));
                let described =
                    described.unwrap_or_else(|| panic!("{at}: {name} is not described"));
                check(document, described, inner, &format!("{at}.{name}"));
            }
        }
        Some("array") => {
            for inner in value
                .as_array()
                .unwrap_or_else(|| panic!("{at}: not a list"))
            {
                check(document, &schema["items"], inner, at);
            }
        }
        Some("string") => assert!(value.is_string(), "{at}: {value}"),
        Some("boolean") => assert!(value.is_boolean(), "{at}: {value}"),
        Some("integer") => assert!(value.is_u64() || value.is_i64(), "{at}: {value}"),
        Some("number") => assert!(value.is_number(), "{at}: {value}"),
        _ => {}
    }
}
