//! Drafts and project setup through the interface, with a worker that plays the planner, the
//! setup role and the probe.

use crate::support::{As, Got, Kit};
use crate::worker::{Worker, agent_report};
use domain::command::{ProbeAnswer, ProbeRow, Report};
use domain::output::{AgentOutput, IntakeOutput, OnboardOutput};
use serde_json::{Value, json};

/// Takes the next work and hands back `report` for it.
fn answer(worker: &Worker<'_>, report: &Report) {
    let attempt = worker.next()["attempt"].clone();
    let body = json!({ "runner": worker.id, "attempt": attempt, "report": report });
    worker.post("/runner/v1/report", &body).ok();
}

fn agent(worker: &Worker<'_>, result: Value) {
    let output: AgentOutput = match result.get("requests").or(result.get("questions")) {
        Some(_) => AgentOutput::Intake(serde_json::from_value::<IntakeOutput>(result).unwrap()),
        None => AgentOutput::Onboard(serde_json::from_value::<OnboardOutput>(result).unwrap()),
    };
    answer(
        worker,
        &Report::Agent(Box::new(agent_report(Some(output), None))),
    );
}

fn probe(worker: &Worker<'_>, commands: &[(&str, ProbeAnswer)]) {
    let rows = commands.iter().map(|(run, answer)| ProbeRow {
        run: (*run).to_string(),
        setup: false,
        answer: answer.clone(),
    });
    answer(worker, &Report::Probe(rows.collect()));
}

fn planned(title: &str, run: &str) -> Value {
    json!({ "outcome": "draft", "requests": [{
        "title": title, "plain_summary": "A search box.", "body": "Add it.", "effort": "small",
        "criteria": [{ "kind": "command", "run": run, "says": "Search finds a page." }] }] })
}

fn delete(kit: &Kit, path: &str, headers: &[(&str, &str)]) -> Got {
    kit.request("DELETE", path, &As::Admin, headers, b"")
}

#[test]
fn a_draft_is_written_asked_about_changed_started_and_then_gone() {
    let kit = Kit::new();
    let project = kit.project();
    let worker = Worker::join(&kit);
    let body = json!({ "project": project, "text": "Add a search box" }).to_string();
    let key = [("idempotency-key", "draft-1")];
    let post = |path: &str, body: &str, headers: &[(&str, &str)]| {
        kit.request("POST", path, &As::Admin, headers, body.as_bytes())
    };
    let made = post("/api/v1/drafts", &body, &key).ok();
    assert_eq!(made["state"], "drafting");
    assert!(made.get("requests").is_none(), "{made}");
    assert_eq!(post("/api/v1/drafts", &body, &key).ok(), made);
    let path = format!("/api/v1/drafts/{}", made["id"].as_str().unwrap());

    let question = json!({ "text": "Which pages?", "options": ["All", "Posts"],
        "recommended": 1, "reversible": true });
    agent(
        &worker,
        json!({ "outcome": "ask", "questions": [question] }),
    );
    let asked = kit.get(&path).ok();
    assert_eq!(asked["state"], "question", "{asked}");
    assert_eq!(asked["questions"][0]["recommended"], "1");
    assert_eq!(
        asked["questions"][0]["options"][0],
        json!({ "id": "0", "label": "All" })
    );
    let start = format!("{path}/start");
    assert_eq!(post(&start, "", &[]).status, 409);

    let revise = format!("{path}/revise");
    assert_eq!(post(&revise, r#"{"text":" "}"#, &[]).status, 422);
    let changed = post(&revise, r#"{"text":"Posts only"}"#, &[]).ok();
    assert_eq!(
        (&changed["state"], &changed["text"]),
        (&json!("drafting"), &json!("Posts only"))
    );
    agent(&worker, planned("Add search", "test -f search"));
    probe(&worker, &[("test -f search", ProbeAnswer::Passed)]);
    let ready = kit.get(&path).ok();
    assert_eq!(ready["state"], "ready", "{ready}");
    assert_eq!(ready["duplicate_of"], Value::Null);
    assert_eq!(
        ready["requests"][0]["done_when"][0],
        json!({ "sentence": "Search finds a page.",
            "detail": { "kind": "command", "text": "test -f search" } })
    );

    let key = [("idempotency-key", "start-1")];
    let started = post(&start, "", &key).ok();
    let ticket = started["tickets"][0]["id"].as_str().unwrap();
    assert_eq!(started["duplicates"], json!([]));
    let line = kit.log.lock().unwrap().join("\n");
    assert!(line.contains(&format!("ticket={ticket}")), "{line}");
    // A started draft is gone, but a repeat of the request that started it is answered.
    assert_eq!(post(&start, "", &key).ok(), started);
    assert_eq!(kit.get(&path).status, 404);
    assert_eq!(post(&start, "", &[]).status, 404);
    assert_eq!(post(&revise, r#"{"text":"more"}"#, &[]).status, 404);
    assert_eq!(delete(&kit, &path, &[]).status, 404);
}

#[test]
fn a_draft_can_be_thrown_away_and_a_failed_request_is_said_plainly() {
    let kit = Kit::new();
    let project = kit.project();
    let new = |project: &str, text: &str| {
        kit.post(
            "/api/v1/drafts",
            &json!({ "project": project, "text": text }),
        )
    };
    assert_eq!(new("nothing", "x").status, 404);
    assert_eq!(new(&project, "  ").status, 422);
    assert_eq!(new(&project, &"a".repeat(20_001)).status, 413);
    let made = new(&project, "Add a feed").ok();
    let id = made["id"].as_str().unwrap();
    let path = format!("/api/v1/drafts/{id}");
    let key = [("idempotency-key", "drop-1")];
    assert_eq!(delete(&kit, &path, &key).ok(), json!({ "removed": id }));
    assert_eq!(delete(&kit, &path, &key).ok(), json!({ "removed": id }));
    assert_eq!(kit.get(&path).status, 404);
    assert_eq!(kit.get("/api/v1/drafts/d-99").status, 404);
}

fn proposal() -> Value {
    json!({ "image": "node:26-bookworm", "setup": [], "notes": "",
        "checks": [
            { "id": "unit", "stage": "fast", "run": "npm test", "what": "Unit tests", "kind": "tests" },
            { "id": "style", "stage": "fast", "run": "npm run lint", "what": "Style", "kind": "lint" }
        ] })
}

fn read_through(worker: &Worker<'_>) {
    agent(worker, proposal());
    let failed = ProbeAnswer::Failed {
        last_lines: "1 error".to_string(),
    };
    probe(
        worker,
        &[("npm test", ProbeAnswer::Passed), ("npm run lint", failed)],
    );
}

#[test]
fn a_project_is_read_shown_and_the_proposal_is_used_as_it_is_or_changed() {
    let kit = Kit::new();
    let project = kit.project();
    let worker = Worker::join(&kit);
    let onboard = format!("/api/v1/projects/{project}/onboard");
    let accept = format!("{onboard}/accept");
    assert_eq!(kit.get(&onboard).status, 404);
    assert_eq!(kit.post(&accept, &json!({})).status, 409);
    assert_eq!(kit.post(&onboard, &json!({})).ok()["state"], "reading");
    read_through(&worker);

    let ready = kit.get(&onboard).ok();
    assert_eq!(ready["state"], "ready", "{ready}");
    let results: Vec<(&str, &str)> = ready["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["kind"].as_str().unwrap(),
                c["result"]["state"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        results,
        [
            ("tests", "passes"),
            ("lint", "fails"),
            ("types", "not_found")
        ]
    );
    assert_eq!(ready["checks"][2]["command"], Value::Null);
    assert!(ready["note"].is_string(), "{ready}");
    assert_eq!(ready["nothing_checks"], false);
    let manifest = ready["manifest"].as_str().unwrap();
    assert!(manifest.contains("npm run lint"), "{manifest}");
    let shown = format!("/api/v1/projects/{project}");
    assert_eq!(kit.get(&shown).ok()["onboarding"], "proposed");

    let key = [("idempotency-key", "accept-1")];
    let used = kit.request("POST", &accept, &As::Admin, &key, b"").ok();
    assert!(used["id"].is_string(), "{used}");
    let line = kit.log.lock().unwrap().join("\n");
    let logged = format!("onboard/accept status=200 project={project} ticket=");
    assert!(line.contains(&logged), "{line}");
    let again = kit.request("POST", &accept, &As::Admin, &key, b"").ok();
    assert_eq!(again["id"], used["id"]);
    assert_eq!(kit.get(&onboard).status, 404);
    assert_eq!(kit.get(&shown).ok()["onboarding"], "accepted");

    // Saving the setup file while a proposal waits uses the proposal, with the changes.
    assert_eq!(kit.post(&onboard, &json!({})).ok()["state"], "reading");
    read_through(&worker);
    let saved = format!("/api/v1/projects/{project}/manifest");
    let read = kit.get(&saved).ok();
    let text = format!(
        "{}\n# changed by hand\n",
        kit.get(&onboard).ok()["manifest"].as_str().unwrap()
    );
    kit.post(&saved, &json!({ "text": text, "version": read["version"] }))
        .ok();
    assert_eq!(kit.get(&onboard).status, 404);
}

/// A draft that is ready to start, with one request per title.
fn ready_draft(kit: &Kit, worker: &Worker<'_>, project: &str, titles: &[&str]) -> String {
    let body = json!({ "project": project, "text": "Add a search box" });
    let made = kit.post("/api/v1/drafts", &body).ok();
    let mut planned_all = planned(titles[0], "test -f search");
    for title in &titles[1..] {
        let one = planned(title, "test -f search")["requests"][0].clone();
        planned_all["requests"].as_array_mut().unwrap().push(one);
    }
    agent(worker, planned_all);
    probe(worker, &[("test -f search", ProbeAnswer::Passed)]);
    let path = format!("/api/v1/drafts/{}", made["id"].as_str().unwrap());
    assert_eq!(kit.get(&path).ok()["state"], "ready");
    path
}

#[test]
fn a_refusal_says_what_is_missing() {
    let kit = Kit::new();
    let project = kit.project();
    let body = json!({ "project": project, "text": "Add a feed" });
    let made = kit.post("/api/v1/drafts", &body).ok();
    let start = format!("/api/v1/drafts/{}/start", made["id"].as_str().unwrap());
    let early = kit.post(&start, &json!({}));
    assert_eq!(early.status, 409);
    assert_eq!(early.json()["message"], "There is nothing to start yet.");
    let accept = format!("/api/v1/projects/{project}/onboard/accept");
    let none = kit.post(&accept, &json!({}));
    assert_eq!(none.status, 409);
    assert_eq!(
        none.json()["message"],
        "There is no proposal waiting to be used."
    );
}

#[test]
fn the_longest_text_is_taken_however_it_is_written() {
    let kit = Kit::new();
    let project = kit.project();
    // Control characters and characters written as two escapes, the longest way to say them.
    for one in [r"\u0001", r"\ud83d\ude00"] {
        let body = format!(
            r#"{{"project":"{project}","text":"{}"}}"#,
            one.repeat(20_000)
        );
        let got = kit.request("POST", "/api/v1/drafts", &As::Admin, &[], body.as_bytes());
        let made = got.ok();
        assert_eq!(made["text"].as_str().unwrap().chars().count(), 20_000);
        let body = format!(r#"{{"text":"{}"}}"#, one.repeat(20_001));
        let path = format!("/api/v1/drafts/{}/revise", made["id"].as_str().unwrap());
        let got = kit.request("POST", &path, &As::Admin, &[], body.as_bytes());
        assert_eq!(got.status, 413);
    }
}

#[test]
fn parts_of_one_draft_that_repeat_each_other_are_not_called_open_requests() {
    let kit = Kit::new();
    let project = kit.project();
    let worker = Worker::join(&kit);
    let path = ready_draft(&kit, &worker, &project, &["Add search", "Add search"]);
    let started = kit.post(&format!("{path}/start"), &json!({})).ok();
    assert_eq!(started["tickets"].as_array().unwrap().len(), 1);
    assert_eq!(started["duplicates"], json!([]), "{started}");
}

#[test]
fn start_change_and_drop_at_the_same_moment_leave_one_outcome() {
    let kit = Kit::new();
    let project = kit.project();
    let worker = Worker::join(&kit);
    for round in 0..4 {
        let title = format!("Add search {round}");
        let path = ready_draft(&kit, &worker, &project, &[&title]);
        let filed = || {
            kit.get("/api/v1/tickets").ok()["items"]
                .as_array()
                .unwrap()
                .len()
        };
        let before = filed();
        let (started, changed, dropped) = std::thread::scope(|s| {
            let a = s.spawn(|| kit.post(&format!("{path}/start"), &json!({})).status);
            let b = s.spawn(|| {
                let body = json!({ "text": "Posts only" });
                kit.post(&format!("{path}/revise"), &body).status
            });
            let c = s.spawn(|| delete(&kit, &path, &[]).status);
            (a.join().unwrap(), b.join().unwrap(), c.join().unwrap())
        });
        let all = [started, changed, dropped];
        assert!(all.iter().all(|s| [200, 404, 409].contains(s)), "{all:?}");
        assert!(!(started == 200 && dropped == 200), "{all:?}");
        assert!(started == 200 || dropped == 200, "{all:?}");
        assert_eq!(filed() - before, usize::from(started == 200), "{all:?}");
        assert_eq!(kit.get(&path).status, 404);
    }
}

#[test]
fn a_repeat_after_a_restart_gets_the_first_answer() {
    let mut kit = Kit::new();
    let project = kit.project();
    let worker = Worker::join(&kit);
    let path = format!(
        "{}/start",
        ready_draft(&kit, &worker, &project, &["Add search"])
    );
    let onboard = format!("/api/v1/projects/{project}/onboard");
    kit.post(&onboard, &json!({})).ok();
    read_through(&worker);
    let saved = format!("/api/v1/projects/{project}/manifest");
    let version = kit.get(&saved).ok()["version"].clone();
    let text = kit.get(&onboard).ok()["manifest"].clone();
    let save = json!({ "text": text, "version": version }).to_string();
    let send = |kit: &Kit, path: &str, key: &str, body: &str| {
        let headers = [("idempotency-key", key)];
        kit.request("POST", path, &As::Admin, &headers, body.as_bytes())
            .ok()
    };
    let started = send(&kit, &path, "start-1", "");
    let used = send(&kit, &saved, "save-1", &save);
    // A save filed as an ordinary request, repeated once a new proposal waits.
    let other = format!("{}\n# by hand\n", text.as_str().unwrap());
    let other = json!({ "text": other, "version": version }).to_string();
    let filed = send(&kit, &saved, "save-2", &other);
    kit.post(&onboard, &json!({})).ok();
    kit.restart_api();
    assert_eq!(
        send(&kit, &path, "start-1", "")["tickets"][0]["id"],
        started["tickets"][0]["id"]
    );
    assert_eq!(send(&kit, &saved, "save-1", &save)["id"], used["id"]);
    let worker = Worker::join(&kit);
    read_through(&worker);
    assert_eq!(send(&kit, &saved, "save-2", &other)["id"], filed["id"]);
}

#[test]
fn every_check_has_its_own_id_and_a_failed_reading_is_said() {
    let kit = Kit::new();
    let project = kit.project();
    let worker = Worker::join(&kit);
    let onboard = format!("/api/v1/projects/{project}/onboard");
    let shown = format!("/api/v1/projects/{project}");
    assert_eq!(kit.get(&shown).ok()["onboarding"], "accepted");
    kit.post(&onboard, &json!({})).ok();
    agent(
        &worker,
        json!({ "image": "node:26-bookworm", "setup": [], "notes": "", "checks": [
            { "id": "types", "stage": "fast", "run": "make docs", "what": "Pages", "kind": "other" }
        ] }),
    );
    probe(&worker, &[("make docs", ProbeAnswer::Passed)]);
    let ready = kit.get(&onboard).ok();
    let mut ids: Vec<&str> = ready["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 4, "{ready}");

    kit.post(&onboard, &json!({})).ok();
    for _ in 0..20 {
        if kit.get(&onboard).ok()["state"] != "reading" {
            break;
        }
        answer(&worker, &Report::Agent(Box::new(agent_report(None, None))));
    }
    let failed = kit.get(&onboard).ok();
    assert_eq!(failed["state"], "failed", "{failed}");
    assert_eq!(failed["error"]["code"], "onboard_failed");
    assert!(failed.get("checks").is_none());
}
