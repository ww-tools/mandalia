//! The workers' protocol through a whole attempt, and the event stream.

use crate::support::{As, Got, Kit};
use domain::command::{
    AgentEnd, AgentReport, Assignment, Command, Head, MergeReport, NewProject, Reply, Report, Work,
};
use domain::output::{AgentClaim, AgentOutput, ImplementOutput, ReviewOutput};
use domain::policy::MergeMode;
use domain::time::{Money, Span};
use domain::types::{CommitSha, ForgeId, PatchId, ProjectId, ProjectKey, Role, TreeHash};
use domain::verify_plan::{
    CriterionFacts, DiffFacts, GateFacts, GateRun, JobFacts, VerifyFacts, VerifyInput,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub struct Worker<'a> {
    kit: &'a Kit,
    pub token: As,
    pub id: String,
}

impl<'a> Worker<'a> {
    pub fn join(kit: &'a Kit) -> Worker<'a> {
        let token = kit.post("/api/v1/runners/tokens", &json!({})).ok()["token"]
            .as_str()
            .unwrap()
            .to_string();
        let token = As::Bearer(token);
        let body = json!({ "labels": ["linux", "docker"], "capacity": 4, "modes": ["container"],
        "version": env!("CARGO_PKG_VERSION"), "holds_credentials": false });
        let id = kit
            .request(
                "POST",
                "/runner/v1/register",
                &token,
                &[],
                body.to_string().as_bytes(),
            )
            .ok()["runner"]
            .as_str()
            .unwrap()
            .to_string();
        Worker { kit, token, id }
    }

    pub fn post(&self, path: &str, body: &Value) -> Got {
        self.kit
            .request("POST", path, &self.token, &[], body.to_string().as_bytes())
    }

    fn claim(&self, wait_ms: u64) -> Vec<Value> {
        let got = self.post(
            "/runner/v1/claim",
            &json!({ "runner": self.id, "wait_ms": wait_ms }),
        );
        got.ok()["assignments"].as_array().unwrap().clone()
    }

    pub fn next(&self) -> Value {
        for _ in 0..20 {
            self.kit.tick();
            if let Some(found) = self.claim(0).into_iter().next() {
                return found;
            }
        }
        panic!("no work was offered");
    }

    pub fn log(&self, attempt: &str, offset: u64, bytes: &[u8]) -> Got {
        let path = format!("/runner/v1/log?attempt={attempt}&offset={offset}");
        self.kit.request("POST", &path, &self.token, &[], bytes)
    }
}

pub fn agent_report(result: Option<AgentOutput>, head: Option<Head>) -> AgentReport {
    AgentReport {
        end: AgentEnd::Finished,
        result,
        invalid: vec![],
        head,
        cost: Money::from_units(1),
        tokens_in: 10,
        tokens_out: 20,
        inputs_opened: vec![],
        inputs_offered: Vec::new(),
        notes_cut: false,
        files: vec![],
        usage: vec![],
        cost_known: true,
    }
}

pub fn implemented() -> Value {
    let commit = |c: char| CommitSha::parse(&c.to_string().repeat(40)).unwrap();
    let result = AgentOutput::Implement(ImplementOutput {
        claim: AgentClaim::Done,
        summary: "Added it.".to_string(),
        plain_summary: "The page is there.".to_string(),
        evidence: vec![],
        questions: vec![],
        discovered: vec![],
    });
    let head = Head {
        sha: commit('c'),
        tree: TreeHash::parse(&"d".repeat(40)).unwrap(),
        patch_id: PatchId::parse(&"e".repeat(40)).unwrap(),
        base: commit('a'),
    };
    serde_json::to_value(Report::Agent(Box::new(agent_report(
        Some(result),
        Some(head),
    ))))
    .unwrap()
}

#[test]
fn a_whole_attempt_goes_through_the_protocol() {
    let kit = Kit::new();
    std::fs::create_dir_all(kit.dir.join("data/secrets")).unwrap();
    std::fs::write(kit.dir.join("data/secrets/token"), "canary-credential-42").unwrap();
    let project = kit.project();
    let ticket = kit.ticket(&project, "add a page");
    let worker = Worker::join(&kit);
    let work = worker.next();
    let attempt = work["attempt"].as_str().unwrap().to_string();
    assert_eq!(work["ticket"], ticket["id"]);
    for id in ["step", "run", "project"] {
        assert!(work[id].is_string(), "{work}");
    }

    let first = worker
        .log(&attempt, 0, b"starting canary-credential-42 now\nhalf ")
        .ok();
    assert_eq!(
        (first["stored"].as_u64(), first["run"].as_str()),
        (Some(39), work["run"].as_str())
    );
    let repeat = worker
        .log(&attempt, 0, b"starting canary-credential-42 now\nhalf ")
        .ok();
    assert_eq!(repeat["stored"], 39);
    assert_eq!(worker.log(&attempt, 500, b"gap").ok()["stored"], 39);
    assert_eq!(worker.log(&attempt, 39, b"done\n").ok()["stored"], 44);
    let log = kit.get(&format!("/api/v1/attempts/{attempt}/log")).ok();
    assert_eq!(log["text"], "starting [removed] now\nhalf done\n");
    assert_eq!(log["done"], false);
    assert_eq!(
        (&log["run"], &log["step"], &log["ticket"]),
        (&work["run"], &work["step"], &work["ticket"])
    );
    let rest = kit
        .get(&format!(
            "/api/v1/attempts/{attempt}/log?from={}",
            log["next"]
        ))
        .ok();
    assert_eq!(rest["text"], "");

    let beat = json!({ "runner": worker.id, "running": [attempt],
        "progress": [{ "attempt": attempt, "log_bytes": 44, "workspace_changed": null,
            "tokens_in": 5, "tokens_out": 6, "cost_micros": 250000, "cost_known": false }] });
    assert_eq!(
        worker.post("/runner/v1/heartbeat", &beat).ok()["cancel"],
        json!([])
    );

    let blob = kit
        .request(
            "PUT",
            &format!("/runner/v1/blob?attempt={attempt}"),
            &worker.token,
            &[],
            b"a file",
        )
        .ok();
    for id in ["step", "run", "ticket", "attempt"] {
        assert!(blob[id].is_string(), "{blob}");
    }
    assert_eq!(
        kit.get(&format!("/api/v1/blobs/{}", blob["hash"].as_str().unwrap()))
            .body,
        b"a file"
    );

    let mut extra = implemented();
    extra["agent"]["surprise"] = json!(1);
    let report = |body: Value| json!({ "runner": worker.id, "attempt": attempt, "report": body });
    let refused = worker.post("/runner/v1/report", &report(extra));
    assert_eq!(
        (refused.status, refused.code().as_str()),
        (400, "bad_request")
    );
    let mut missing = report(implemented());
    missing["files"] = json!([{ "name": "x", "blob": "0".repeat(64) }]);
    assert_eq!(
        worker.post("/runner/v1/report", &missing).ok()["code"],
        "blob_missing"
    );

    let accepted = worker
        .post("/runner/v1/report", &report(implemented()))
        .ok();
    assert_eq!(accepted["accepted"], true, "{accepted}");
    assert_eq!(accepted["step"], work["step"]);
    let late = worker
        .post("/runner/v1/report", &report(implemented()))
        .ok();
    assert_eq!(
        (late["accepted"].as_bool(), late["code"].as_str()),
        (Some(false), Some("attempt_finished"))
    );
    assert_eq!(worker.log(&attempt, 44, b"more\n").code(), "conflict");

    let detail = kit.get(&format!("/api/v1/attempts/{attempt}")).ok();
    assert_eq!(
        (detail["state"].as_str(), detail["role"].as_str()),
        (Some("succeeded"), Some("Builder"))
    );
    assert!(detail["started_at"].is_string(), "{detail}");
    let next = worker.next();
    assert!(next["work"]["verify"].is_object(), "{next}");
    let shown = kit
        .get(&format!(
            "/api/v1/tickets/{}",
            ticket["id"].as_str().unwrap()
        ))
        .ok();
    assert_eq!(shown["stage"], "checking", "{shown}");
    assert_eq!(shown["cost"]["amount"], 1.0);
    let lines = kit.log.lock().unwrap().join("\n");
    assert!(lines.contains(&format!("attempt={attempt}")) && !lines.contains("canary-credential"));
}

#[test]
fn a_cancelled_request_is_told_to_the_worker() {
    let kit = Kit::new();
    let project = kit.project();
    let ticket = kit.ticket(&project, "add a page");
    let worker = Worker::join(&kit);
    let work = worker.next();
    let attempt = work["attempt"].as_str().unwrap();
    kit.post(
        &format!("/api/v1/tickets/{}/cancel", ticket["id"].as_str().unwrap()),
        &json!({}),
    )
    .ok();
    let beat = json!({ "runner": worker.id, "running": [attempt], "progress": [] });
    let answer = worker.post("/runner/v1/heartbeat", &beat).ok();
    let told = [&answer["cancel"], &answer["unwanted"]]
        .iter()
        .flat_map(|l| l.as_array().unwrap())
        .any(|one| {
            one["attempt"] == json!(attempt)
                && one["step"] == work["step"]
                && one["run"] == work["run"]
                && one["ticket"] == work["ticket"]
        });
    assert!(told, "{answer}");
}

#[test]
fn a_waiting_claim_returns_as_soon_as_there_is_work_and_records_nothing_before() {
    let kit = Kit::new();
    let project = kit.project();
    let worker = Worker::join(&kit);
    kit.tick();
    std::thread::scope(|scope| {
        let start = Instant::now();
        let waiting = scope.spawn(|| worker.claim(20_000));
        std::thread::sleep(Duration::from_millis(400));
        assert!(!waiting.is_finished());
        kit.ticket(&project, "add a page");
        for _ in 0..3 {
            kit.tick();
        }
        assert_eq!(waiting.join().unwrap().len(), 1);
        assert!(start.elapsed() < Duration::from_secs(15));
    });
    let empty = Instant::now();
    assert!(worker.claim(300).is_empty());
    assert!(empty.elapsed() >= Duration::from_millis(300));
}

#[test]
fn a_worker_acts_only_for_itself() {
    let kit = Kit::new();
    let project = kit.project();
    kit.ticket(&project, "add a page");
    let (first, second) = (Worker::join(&kit), Worker::join(&kit));
    assert_ne!(first.id, second.id);
    let work = first.next();
    let attempt = work["attempt"].as_str().unwrap();
    let other = second.post("/runner/v1/claim", &json!({ "runner": first.id }));
    assert_eq!(other.status, 403);
    assert_eq!(second.log(attempt, 0, b"x").status, 403);
    let report = json!({ "runner": second.id, "attempt": attempt, "report": implemented() });
    assert_eq!(
        second.post("/runner/v1/report", &report).ok()["code"],
        "wrong_runner"
    );
    let again = first.post(
        "/runner/v1/register",
        &json!({ "labels": [], "capacity": 1, "modes": ["native"],
            "version": env!("CARGO_PKG_VERSION"), "holds_credentials": false }),
    );
    assert_eq!(again.ok()["runner"], first.id.as_str());
    for body in [
        json!({ "labels": [], "capacity": 0, "modes": [], "version": env!("CARGO_PKG_VERSION") }),
        json!({ "labels": [], "capacity": 1, "modes": ["odd"], "version": env!("CARGO_PKG_VERSION") }),
        json!({ "labels": [""], "capacity": 1, "modes": [], "version": env!("CARGO_PKG_VERSION") }),
    ] {
        let mut body = body;
        body["version"] = json!(env!("CARGO_PKG_VERSION"));
        body["holds_credentials"] = json!(false);
        assert_eq!(
            first.post("/runner/v1/register", &body).status,
            400,
            "{body}"
        );
    }
    let old = json!({ "labels": [], "capacity": 1, "modes": ["native"],
        "version": "0.0.1", "holds_credentials": false });
    let refused = first.post("/runner/v1/register", &old);
    assert_eq!(refused.status, 409);
    assert!(
        String::from_utf8_lossy(&refused.body).contains("different version"),
        "{:?}",
        refused.body
    );
    // Another version may send other fields; it is still told what is wrong.
    for other in [
        json!({ "labels": [], "capacity": 1, "modes": [] }),
        json!({ "version": "9.0.0", "something_new": 1 }),
    ] {
        let refused = first.post("/runner/v1/register", &other);
        assert_eq!(refused.status, 409, "{other}");
    }
    let other = first.post(
        "/runner/v1/register",
        &json!({ "labels": [], "capacity": 1, "modes": [], "version": "0.0.0-old" }),
    );
    assert_eq!(other.status, 409);
    let said = String::from_utf8_lossy(&other.body);
    assert!(said.contains("This worker is version 0.0.0-old"), "{said}");
    assert_eq!(first.log("a-999", 0, b"x").status, 404);
    assert_eq!(first.log("nonsense", 0, b"x").status, 400);
    let listed = kit.get("/api/v1/runners").ok();
    assert_eq!(listed["items"].as_array().unwrap().len(), 2);
}

/// The next event's number and data; ticks and comments are passed over.
fn event(stream: &mut wire::StreamReply) -> (u64, Value) {
    let mut id = None;
    // Comments keep the connection open, so a lost event would otherwise be waited for always.
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(Instant::now() < until, "no event came");
        let line = stream.next_line().unwrap().expect("the stream ended");
        if let Some(number) = line.strip_prefix("id: ") {
            id = Some(number.parse().unwrap());
        } else if let (Some(data), Some(number)) = (line.strip_prefix("data: "), id) {
            return (number, serde_json::from_str(data).unwrap());
        }
    }
}

#[test]
fn the_stream_loses_and_repeats_nothing_across_a_reconnect() {
    let kit = Kit::new();
    let mut live = kit.open("/api/v1/stream", &As::Admin, &[]);
    assert_eq!(
        (live.status, live.headers.get("content-type")),
        (200, Some("text/event-stream"))
    );
    let project = kit.project();
    let (first, data) = event(&mut live);
    assert_eq!(data["seq"].as_u64(), Some(first));
    assert_eq!(data["kind"], "project.added");
    assert!(data["summary"].as_str().unwrap().ends_with('.'));
    drop(live);
    for title in ["one thing", "another matter"] {
        kit.ticket(&project, title);
    }
    let last = first.to_string();
    let mut again = kit.open("/api/v1/stream", &As::Admin, &[("last-event-id", &last)]);
    let newest = kit.get("/api/v1/activity?limit=1").ok()["items"][0]["seq"]
        .as_u64()
        .unwrap();
    let mut expected = first;
    while expected < newest {
        expected += 1;
        assert_eq!(event(&mut again).0, expected);
    }
    kit.tick();
    loop {
        let line = again.next_line().unwrap().expect("the stream ended");
        if line == "event: tick" {
            break;
        }
    }
    let bad = kit.request(
        "GET",
        "/api/v1/stream",
        &As::Admin,
        &[("last-event-id", "x")],
        b"",
    );
    assert_eq!(bad.status, 400);
}

/// What a worker reports when everything it was asked for went well.
fn success(assignment: &Value) -> Value {
    let work: Assignment = serde_json::from_value(assignment.clone()).unwrap();
    let report = match &work.work {
        Work::Agent(agent) if agent.role == Role::Review => Report::Agent(Box::new(agent_report(
            Some(AgentOutput::Review(ReviewOutput { findings: vec![] })),
            None,
        ))),
        Work::Agent(_) => return implemented(),
        Work::Verify(verify) => Report::Verify(passing(&verify.input)),
        Work::MergeCandidate(merge) => Report::MergeCandidate(MergeReport::Candidate {
            commit: CommitSha::parse(&"f".repeat(40)).unwrap(),
            tree: TreeHash::parse(&"d".repeat(40)).unwrap(),
            base: merge.onto.clone(),
            facts: Box::new(passing(&merge.input)),
        }),
        Work::Probe(_) => Report::Probe(Vec::new()),
        Work::Command(_) => Report::Command {
            exit_code: 0,
            outputs: vec![],
        },
    };
    serde_json::to_value(report).unwrap()
}

fn passing(input: &VerifyInput) -> VerifyFacts {
    VerifyFacts {
        diff: Some(DiffFacts {
            empty: false,
            changed_tests: vec![],
        }),
        gates: input
            .gates
            .iter()
            .map(|g| GateFacts {
                gate: g.gate.id.clone(),
                first: GateRun {
                    pass: true,
                    failing_tests: vec![],
                    reused: false,
                },
                rerun: None,
                base: None,
                on_base: None,
                excused: false,
            })
            .collect(),
        criteria: input
            .criteria
            .iter()
            .enumerate()
            .map(|(index, _)| CriterionFacts {
                index,
                on_head: Some(JobFacts {
                    pass: true,
                    detail: "it passed".to_string(),
                }),
                on_base: None,
            })
            .collect(),
        ..VerifyFacts::default()
    }
}

/// Plays the ticket's work, all well, until `done` holds.
pub fn play(worker: &Worker<'_>, done: impl Fn() -> bool) {
    for _ in 0..40 {
        if done() {
            return;
        }
        worker.kit.tick();
        for assignment in worker.claim(0) {
            let report = json!({ "runner": worker.id, "attempt": assignment["attempt"], "report": success(&assignment) });
            let answer = worker.post("/runner/v1/report", &report).ok();
            assert_eq!(answer["accepted"], true, "{answer} {assignment}");
        }
    }
    panic!("the work never got there");
}

#[test]
fn a_change_is_built_approved_published_and_taken_back() {
    let kit = Kit::new();
    let project = kit.project();
    let policy = domain::policy::Policy {
        merge: MergeMode::Approval,
        ..domain::policy::Policy::default()
    };
    kit.submit(Command::SetPolicy(Box::new(policy)));
    assert_eq!(kit.get("/api/v1/status").ok()["publishing"], "ask");
    let ticket = kit.ticket(&project, "add a page");
    let id = ticket["id"].as_str().unwrap();
    let shown = || kit.get(&format!("/api/v1/tickets/{id}")).ok();
    let worker = Worker::join(&kit);
    play(&worker, || shown()["stage"] == "needs_you");

    let waiting = kit.get("/api/v1/needs-you").ok();
    let item = &waiting["items"][0];
    assert_eq!(
        (item["kind"].as_str(), item["ticket"].as_str()),
        (Some("approval"), Some(id)),
        "{waiting}"
    );
    assert!(item["run"].is_string());
    let decide = format!(
        "/api/v1/approvals/{}/decide",
        item["step"].as_str().unwrap()
    );
    let wrong = kit.post(&decide, &json!({ "approved": true, "note": "and more" }));
    assert_eq!(wrong.status, 400);
    assert_eq!(
        kit.post(&decide, &json!({ "approved": true })).ok()["ticket"],
        id
    );
    assert_eq!(
        kit.post(&decide, &json!({ "approved": true })).code(),
        "conflict"
    );
    play(&worker, || shown()["stage"] == "published");

    let done = shown();
    assert!(done["merged_commit"].is_string(), "{done}");
    assert_eq!(done["column"], "done_today");
    assert_eq!(done["criteria"][0]["result"]["state"], "passed");
    assert_eq!(done["undo"], json!({ "available": true }));
    // The page shows an attempt's role by its name, as everywhere else.
    let roles: Vec<&str> = done["attempts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["role"].as_str())
        .collect();
    assert!(roles.contains(&"Builder"), "{roles:?}");
    assert!(
        done["timeline"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["attempt"].is_string())
    );
    // enforces: L29 (the figures a person reads).
    let metrics = kit.get("/api/v1/metrics").ok();
    assert_eq!(metrics["total"]["first_pass_rate"], 1.0, "{metrics}");
    assert_eq!(metrics["total"]["samples"], 1, "{metrics}");
    assert_eq!(metrics["total"]["cost_at_least"], false, "{metrics}");
    let brief = domain::brief_of(domain::types::Role::Implement);
    assert!(
        metrics["by_brief"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["key"] == format!("implement {brief}")),
        "{metrics}"
    );
    let listed = kit.get("/api/v1/roles").ok();
    let builder = &listed["items"][2];
    assert_eq!(builder["brief"], brief, "{builder}");
    assert_eq!(builder["doing"]["first_pass_rate"], 1.0, "{builder}");

    let undo = format!("/api/v1/tickets/{id}/undo");
    let filed = kit.post(&undo, &json!({})).ok()["ticket"]["id"].clone();
    assert_eq!(kit.post(&undo, &json!({})).ok()["ticket"]["id"], filed);
    assert_eq!(
        shown()["undo"],
        json!({ "available": false, "filed": filed })
    );
}

#[test]
fn asking_for_changes_starts_again_with_the_note() {
    let kit = Kit::new();
    let project = kit.project();
    let policy = domain::policy::Policy {
        merge: MergeMode::Approval,
        ..domain::policy::Policy::default()
    };
    kit.submit(Command::SetPolicy(Box::new(policy)));
    let ticket = kit.ticket(&project, "add a page");
    let id = ticket["id"].as_str().unwrap();
    let worker = Worker::join(&kit);
    play(&worker, || {
        kit.get("/api/v1/needs-you").ok()["items"][0]["kind"] == "approval"
    });
    let step = kit.get("/api/v1/needs-you").ok()["items"][0]["step"]
        .as_str()
        .unwrap()
        .to_string();
    let decide = format!("/api/v1/approvals/{step}/decide");
    kit.post(
        &decide,
        &json!({ "approved": false, "note": "Make it blue." }),
    )
    .ok();
    let shown = kit.get(&format!("/api/v1/tickets/{id}")).ok();
    assert!(
        shown["body"]
            .as_str()
            .unwrap()
            .ends_with("Change asked for: Make it blue."),
        "{shown}"
    );
    assert_ne!(shown["stage"], "stuck");
}

#[test]
fn a_stuck_request_waits_for_the_person_and_is_tried_again() {
    let kit = Kit::new();
    let project = kit.project();
    let mut policy = domain::policy::Policy::default();
    policy.escalation.escalate_at = 1;
    policy.escalation.diagnose_at = 1;
    policy.escalation.park_at = 2;
    assert_eq!(
        kit.submit(Command::SetPolicy(Box::new(policy))),
        Reply::Done
    );
    let ticket = kit.ticket(&project, "add a page");
    let id = ticket["id"].as_str().unwrap();
    let worker = Worker::join(&kit);
    let mut failed = implemented();
    failed["agent"]["result"]["result"]["outcome"] = json!("failed");
    failed["agent"]["head"] = Value::Null;
    // Whatever it is asked to do, it does not manage it.
    for _ in 0..20 {
        kit.tick();
        for work in worker.claim(0) {
            let report =
                json!({ "runner": worker.id, "attempt": work["attempt"], "report": failed });
            assert_eq!(
                worker.post("/runner/v1/report", &report).ok()["accepted"],
                true
            );
        }
    }

    let shown = kit.get(&format!("/api/v1/tickets/{id}")).ok();
    assert_eq!(
        (shown["stage"].as_str(), shown["waiting_on_you"].as_str()),
        (Some("stuck"), Some("stuck")),
        "{shown}"
    );
    assert!(shown["note"].as_str().unwrap().starts_with("Stopped: "));
    let item = shown["needs_you"][0].clone();
    assert!(
        item["kind"] == "stuck" && !item["tried"].as_array().unwrap().is_empty(),
        "{item}"
    );
    let again = format!("/api/v1/tickets/{id}/restart");
    let restarted = kit
        .post(&again, &json!({ "change": "Keep it small." }))
        .ok();
    assert_ne!(restarted["stage"], "stuck");
}

#[test]
fn the_mark_of_each_brief_is_that_of_the_template_the_role_carries() {
    for role in agents::roles().unwrap() {
        let which: domain::types::Role =
            serde_json::from_value(json!(role.id)).expect("a role the kernel knows");
        assert_eq!(domain::brief_of(which), domain::brief_mark(&role.brief));
    }
}

/// enforces: L29
#[test]
fn l29_the_figures_show_queue_age_flaky_share_and_self_work_share() {
    let kit = Kit::new();
    let theirs = kit.project();
    let own = ProjectId::parse("own").unwrap();
    kit.submit(Command::AddProject(Box::new(NewProject {
        id: own.clone(),
        key: ProjectKey::parse("OWN").unwrap(),
        name: "own".to_string(),
        forge: ForgeId::parse("local").unwrap(),
        remote: None,
        default_branch: None,
        kernel_project: true,
        folder: None,
        manifest: None,
    })));
    kit.submit(Command::MainMoved {
        project: own,
        sha: CommitSha::parse(&"a".repeat(40)).unwrap(),
        tree: TreeHash::parse(&"b".repeat(40)).unwrap(),
    });
    let mut policy = domain::policy::Policy::default();
    policy.budget.self_work_share_percent = 100;
    kit.submit(Command::SetPolicy(Box::new(policy)));

    let tickets = [
        kit.ticket(&theirs, "add a page"),
        kit.ticket("own", "add a list"),
    ];
    kit.advance(Span::from_hours(1));
    let figures = || kit.get("/api/v1/metrics").ok();
    let waiting = figures()["queue_age_seconds"].as_u64().unwrap();
    assert!((3600..3700).contains(&waiting), "{waiting}");

    let published = |t: &Value| {
        let id = t["id"].as_str().unwrap();
        kit.get(&format!("/api/v1/tickets/{id}")).ok()["stage"] == "published"
    };
    let worker = Worker::join(&kit);
    let mut flaked = false;
    for _ in 0..80 {
        if tickets.iter().all(published) {
            break;
        }
        kit.tick();
        for assignment in worker.claim(0) {
            let mut said = success(&assignment);
            let work: Assignment = serde_json::from_value(assignment.clone()).unwrap();
            if let Work::Verify(verify) = &work.work
                && !flaked
            {
                flaked = true;
                said = serde_json::to_value(Report::Verify(one_flaky(&verify.input))).unwrap();
            }
            let report =
                json!({ "runner": worker.id, "attempt": assignment["attempt"], "report": said });
            worker.post("/runner/v1/report", &report).ok();
        }
    }
    assert!(tickets.iter().all(published), "the work never got there");
    let after = figures();
    assert_eq!(after["queue_age_seconds"], 0, "{after}");
    let share = after["self_work_share"].as_f64().unwrap();
    assert!((0.3..0.7).contains(&share), "{after}");
    let flaky = after["flake_rate"].as_f64().unwrap();
    assert!(flaky > 0.0 && flaky < 0.5, "{after}");
}

/// Every gate green, but one that failed on a test once and passed when run again.
fn one_flaky(input: &VerifyInput) -> VerifyFacts {
    let mut facts = passing(input);
    let run = |pass: bool| GateRun {
        pass,
        failing_tests: if pass {
            Vec::new()
        } else {
            serde_json::from_value(json!(["suite::slow"])).unwrap()
        },
        reused: false,
    };
    let gate = facts.gates.first_mut().expect("the project has a gate");
    gate.first = run(false);
    gate.rerun = Some(run(true));
    gate.base = Some(run(true));
    facts
}
