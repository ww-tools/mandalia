//! Who may send a body, and the ids that go with every answer and log line about a piece of
//! work (spec 07-build-plan.md section 3).

use crate::support::{As, Got, Kit};
use crate::worker::{Worker, implemented};
use api::routes::ROUTES;
use domain::command::{Command, NewIncident, NewKind, NewTicket, Reply};
use domain::model::infra::{IncidentKind, ReplayRange};
use domain::model::ticket::Assignee;
use domain::types::ProjectId;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// Sends the head of a request and as much of its body as is taken; returns the status.
pub fn offer(port: u16, head: &str, body: usize) -> u16 {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream.write_all(head.as_bytes()).unwrap();
    let mut writer = stream.try_clone().unwrap();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let piece = vec![b'a'; 64 * 1024];
            let mut sent = 0;
            while sent < body && writer.write_all(&piece).is_ok() {
                sent += piece.len();
            }
        });
        let mut status = [0_u8; 12];
        stream.read_exact(&mut status).unwrap();
        std::str::from_utf8(&status[9..]).unwrap().parse().unwrap()
    })
}

pub fn head(method: &str, path: &str, who: &str, length: usize) -> String {
    format!("{method} {path} HTTP/1.1\r\nhost: 127.0.0.1\r\n{who}content-length: {length}\r\n\r\n")
}

/// The port of the workers' listener.
pub fn workers_port(kit: &Kit) -> u16 {
    match kit.api().runner_address() {
        wire::Bound::Tcp(a) => a.port(),
        #[allow(unreachable_patterns)]
        _ => panic!("the tests listen on loopback"),
    }
}

#[test]
fn nobody_gets_a_body_read_before_they_are_let_in() {
    let kit = Kit::new();
    let worker = kit.api().issue_token(api::TokenRole::Runner, None).unwrap();
    let worker = format!("authorization: Bearer {worker}\r\n");
    let admin = format!("authorization: Bearer {}\r\n", kit.admin);
    let big = 32 * 1024 * 1024;
    let (main, workers) = (kit.port(), workers_port(&kit));
    for (port, method, path, who, status) in [
        (workers, "PUT", "/runner/v1/blob", "", 401),
        (
            workers,
            "PUT",
            "/runner/v1/blob",
            "authorization: Bearer no\r\n",
            401,
        ),
        // A worker that has not registered stores nothing.
        (workers, "PUT", "/runner/v1/blob", worker.as_str(), 403),
        (workers, "PUT", "/runner/v1/blob", admin.as_str(), 403),
        (workers, "POST", "/runner/v1/nothing", "", 401),
        (workers, "POST", "/runner/v1/nothing", worker.as_str(), 404),
        (main, "POST", "/api/v1/tickets", "", 401),
        (main, "POST", "/api/v1/drafts", "", 401),
        (main, "POST", "/api/v1/drafts", worker.as_str(), 403),
        (main, "POST", "/api/v1/drafts", admin.as_str(), 413),
        (main, "POST", "/api/v1/drafts/d-1/revise", "", 401),
        (main, "POST", "/api/v1/drafts/d-1/start", "", 401),
        (main, "DELETE", "/api/v1/drafts/d-1", "", 401),
        (main, "POST", "/api/v1/projects/demo/onboard", "", 401),
        (
            main,
            "POST",
            "/api/v1/projects/demo/onboard/accept",
            "",
            401,
        ),
        (main, "POST", "/api/v1/tickets", worker.as_str(), 403),
        (main, "POST", "/api/v1/tickets", admin.as_str(), 413),
        (main, "PUT", "/api/v1/tickets", "", 401),
        (main, "POST", "/index.html", "", 401),
    ] {
        let before = kit.api().bytes_received();
        let request = head(method, path, who, big);
        let length = request.len() as u64;
        assert_eq!(offer(port, &request, big), status, "{method} {path} {who}");
        let read = kit.api().bytes_received() - before;
        assert!(
            (length..=64 * 1024).contains(&read),
            "{method} {path}: {read} bytes read"
        );
    }
}

#[test]
fn a_route_takes_no_more_than_its_own_limit() {
    let kit = Kit::new();
    // A route of 64 KiB on a listener that takes 1 MiB.
    let admin = format!("authorization: Bearer {}\r\n", kit.admin);
    let over = head("POST", "/api/v1/pause", &admin, 64 * 1024 + 1);
    assert_eq!(offer(kit.port(), &over, 0), 413);
    // Without an announced length, it is refused as it arrives.
    let chunked = format!(
        "POST /api/v1/pause HTTP/1.1\r\nhost: 127.0.0.1\r\n{admin}transfer-encoding: chunked\r\n\r\n10001\r\n"
    );
    assert_eq!(offer(kit.port(), &chunked, 64 * 1024 + 1), 413);
}

/// The ids one request is about.
type Ids = Vec<(&'static str, String)>;

/// What a route said about a piece of work, and the ids it and its log line must name.
struct Ask(Got, Ids);

/// The values anywhere in a document.
fn holds(document: &Value, id: &str) -> bool {
    match document {
        Value::String(text) => text == id,
        Value::Array(items) => items.iter().any(|v| holds(v, id)),
        Value::Object(map) => map.values().any(|v| holds(v, id)),
        Value::Null | Value::Bool(_) | Value::Number(_) => false,
    }
}

fn check(kit: &Kit, method: &str, path: &str, got: &Got, ids: &Ids, line: &str) {
    assert!(!ids.is_empty());
    // What git says and a fetched file are not documents of ours; there the log line names the work.
    let answer: Option<Value> = serde_json::from_slice(&got.body).ok();
    let raw = path.contains("/git/") || path.ends_with("{hash}");
    for (kind, id) in ids {
        if !raw {
            let answer = answer
                .as_ref()
                .unwrap_or_else(|| panic!("{method} {path}: {}", got.status));
            assert!(
                holds(answer, id),
                "{method} {path}: no {kind} {id} in {answer}"
            );
        }
        assert!(
            line.split(' ').any(|part| part == format!("{kind}={id}")),
            "{method} {path}: no {kind}={id} in the line `{line}` ({} {:?})",
            got.status,
            kit.log.lock().unwrap().len()
        );
    }
}

/// The one attempt of this test and what it belongs to.
struct Work {
    kit: &'static Kit,
    project: String,
    worker: Worker<'static>,
    ticket: String,
    other: String,
    run: String,
    step: String,
    attempt: String,
}

impl Work {
    fn taken() -> Work {
        let kit: &'static Kit = Box::leak(Box::new(Kit::new()));
        let project = kit.project();
        let new = |title: &str| {
            kit.ticket(&project, title)["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let worker = Worker::join(kit);
        let ticket = new("add a page");
        let work = worker.next();
        let of = |name: &str| work[name].as_str().unwrap().to_string();
        assert_eq!(of("ticket"), ticket);
        Work {
            other: new("add another page"),
            run: of("run"),
            step: of("step"),
            attempt: of("attempt"),
            kit,
            project,
            worker,
            ticket,
        }
    }

    /// These of the four ids.
    fn ids(&self, kinds: &[&str]) -> Ids {
        let all = [
            ("ticket", &self.ticket),
            ("run", &self.run),
            ("step", &self.step),
            ("attempt", &self.attempt),
        ];
        all.into_iter()
            .filter(|(kind, _)| kinds.contains(kind))
            .map(|(kind, id)| (kind, id.clone()))
            .collect()
    }

    fn all(&self) -> Ids {
        self.ids(&["ticket", "run", "step", "attempt"])
    }

    /// Asks one of the workers' routes about the attempt.
    fn as_worker(&self, method: &str, path: &str, hash: &str) -> Ask {
        let bearer = |method: &str, path: &str, body: &[u8]| {
            self.kit
                .request(method, path, &self.worker.token, &[], body)
        };
        let send = |body: Value| bearer("POST", path, body.to_string().as_bytes());
        let (attempt, repository) = (&self.attempt, format!("{}.git", self.project));
        let got = match (method, path) {
            ("POST", "/runner/v1/log") => {
                let path = format!("{path}?attempt={attempt}&offset=0");
                bearer("POST", &path, b"a\n")
            }
            // A heartbeat names only what is to stop, which is nothing here.
            ("POST", "/runner/v1/heartbeat") => {
                let body =
                    json!({ "runner": self.worker.id, "running": [attempt], "progress": [] });
                return Ask(send(body), Vec::new());
            }
            ("PUT", _) => bearer("PUT", &format!("{path}?attempt={attempt}"), b"a file"),
            ("GET", "/runner/v1/blob/{hash}") => {
                let path = format!("/runner/v1/blob/{hash}?attempt={attempt}");
                bearer("GET", &path, b"")
            }
            ("GET", _) => {
                let path = path.replace("{repository}", &repository);
                bearer("GET", &format!("{path}?service=git-upload-pack"), b"")
            }
            ("POST", "/runner/v1/report") => send(json!({
                "runner": self.worker.id, "attempt": attempt, "report": implemented()
            })),
            _ => bearer("POST", &path.replace("{repository}", &repository), b"0000"),
        };
        Ask(got, self.all())
    }

    /// Asks one of the app's routes about the attempt or a request.
    fn as_person(&self, method: &str, path: &str) -> Ask {
        let at = |id: &str| path.replace("{id}", id);
        let admin = |path: &str, body: &[u8]| self.kit.request("POST", path, &As::Admin, &[], body);
        let get = |id: &str, kinds: &[&str]| Ask(self.kit.get(&at(id)), self.ids(kinds));
        match (method, path) {
            ("GET", "/api/v1/tickets/{id}") => get(&self.ticket, &["ticket"]),
            ("GET", "/api/v1/runs/{id}") => get(&self.run, &["ticket", "run"]),
            ("GET", "/api/v1/tickets/{id}/diff") => get(&self.ticket, &["ticket"]),
            ("GET", "/api/v1/runs/{id}/artifacts") => get(&self.run, &["run"]),
            ("GET", _) => get(&self.attempt, &["ticket", "run", "step", "attempt"]),
            (_, "/api/v1/approvals/{step}/decide") => Ask(
                admin(&path.replace("{step}", &self.step), br#"{"approved":true}"#),
                self.ids(&["step"]),
            ),
            (_, "/api/v1/questions/{id}/answer") => Ask(
                admin(&at(&self.other), br#"{"option":"0"}"#),
                vec![("ticket", self.other.clone())],
            ),
            _ => Ask(admin(&at(&self.ticket), b"{}"), self.ids(&["ticket"])),
        }
    }
}

/// The routes about the attempt, in an order in which each still finds what it asks about.
const ABOUT_THE_ATTEMPT: &[(&str, &str)] = &[
    ("GET", "/api/v1/tickets/{id}"),
    ("GET", "/api/v1/runs/{id}"),
    ("GET", "/api/v1/attempts/{id}"),
    ("POST", "/runner/v1/log"),
    ("GET", "/api/v1/attempts/{id}/log"),
    ("POST", "/runner/v1/heartbeat"),
    ("PUT", "/runner/v1/blob"),
    ("GET", "/runner/v1/blob/{hash}"),
    ("GET", "/runner/v1/git/{repository}/info/refs"),
    ("POST", "/runner/v1/git/{repository}/git-upload-pack"),
    ("POST", "/runner/v1/git/{repository}/git-receive-pack"),
    ("POST", "/runner/v1/report"),
    ("POST", "/api/v1/approvals/{step}/decide"),
    ("POST", "/api/v1/questions/{id}/answer"),
    ("POST", "/api/v1/tickets/{id}/cancel"),
    ("GET", "/api/v1/tickets/{id}/diff"),
    ("GET", "/api/v1/runs/{id}/artifacts"),
    ("POST", "/api/v1/tickets/{id}/restart"),
    ("POST", "/api/v1/tickets/{id}/undo"),
];

/// Routes about no one piece of work.
const ABOUT_NOTHING: &[&str] = &[
    "/api/v1/drafts",
    "/api/v1/drafts/{id}",
    "/api/v1/drafts/{id}/revise",
    "/api/v1/projects/{id}/onboard",
    "/api/v1/about",
    "/api/v1/backups",
    "/api/v1/backups/{id}/restore",
    "/api/v1/blobs/{hash}",
    "/api/v1/catalogue",
    "/api/v1/config",
    "/api/v1/config/history",
    "/api/v1/config/history/{version}/restore",
    "/api/v1/config/schema",
    "/api/v1/doctor",
    "/api/v1/heartbeat",
    "/api/v1/doctor/{id}/repair",
    "/api/v1/folders",
    "/api/v1/metrics",
    "/api/v1/openapi.json",
    "/api/v1/parity",
    "/api/v1/pause",
    "/api/v1/personal",
    "/api/v1/projects",
    "/api/v1/projects/{id}",
    "/api/v1/resume",
    "/api/v1/roles",
    "/api/v1/runners",
    "/api/v1/runners/tokens",
    "/api/v1/schedules",
    "/api/v1/schedules/{id}/disable",
    "/api/v1/schedules/{id}/enable",
    "/api/v1/secrets",
    "/api/v1/secrets/{name}",
    "/api/v1/secrets/{name}/test",
    "/api/v1/services",
    "/api/v1/services/{id}/disable",
    "/api/v1/services/{id}/enable",
    "/api/v1/session/grant",
    "/api/v1/setup",
    "/api/v1/setup/{step}",
    "/api/v1/status",
    "/api/v1/stream",
    "/enter/{code}",
    "/healthz",
    "/readyz",
    "/runner/v1/register",
];

/// Routes about work that `the_rest_about_work` checks; a claim, which names all four of every
/// assignment, is checked in `worker.rs`.
const ABOUT_OTHER_WORK: &[&str] = &[
    // These two file requests; `drafts.rs` walks through them.
    "/api/v1/drafts/{id}/start",
    "/api/v1/projects/{id}/onboard/accept",
    "/runner/v1/claim",
    "/api/v1/activity",
    "/api/v1/tickets",
    "/api/v1/needs-you",
    "/api/v1/runs",
    "/api/v1/incidents",
    "/api/v1/incidents/{id}/clear",
    "/api/v1/incidents/{id}/replay",
    "/api/v1/projects/{id}/manifest",
    "/api/v1/projects/{id}/pipelines/{pipeline}/start",
    "/api/v1/schedules/{id}/run",
];

#[test]
fn every_answer_and_log_line_about_work_carries_its_ids() {
    // A new route is put in one of the three.
    for route in ROUTES {
        let known = ABOUT_THE_ATTEMPT.contains(&(route.method, route.path))
            || ABOUT_NOTHING.contains(&route.path)
            || ABOUT_OTHER_WORK.contains(&route.path);
        assert!(
            known,
            "{} {}: say what it is about",
            route.method, route.path
        );
    }
    let work = Work::taken();
    let mut hash = String::new();
    for (method, path) in ABOUT_THE_ATTEMPT {
        let Ask(got, ids) = if path.starts_with("/runner/") {
            work.as_worker(method, path, &hash)
        } else {
            work.as_person(method, path)
        };
        let line = line_of(work.kit, method, path);
        if *path == "/runner/v1/heartbeat" {
            for (kind, id) in work.all() {
                assert!(line.contains(&format!("{kind}={id}")), "{line}");
            }
        } else {
            check(work.kit, method, path, &got, &ids, &line);
        }
        if *method == "PUT" {
            hash = got.ok()["hash"].as_str().unwrap().to_string();
        }
    }
    the_rest_about_work(work.kit, &work.project, &work.ticket, &work.run);
}

/// The last line written for one route.
fn line_of(kit: &Kit, method: &str, route: &str) -> String {
    let found = format!("method={method} route={route} ");
    let log = kit.log.lock().unwrap();
    let line = log.iter().rev().find(|l| l.contains(&found));
    line.unwrap_or_else(|| panic!("no line for {method} {route}"))
        .clone()
}

/// The routes that make or list work.
fn the_rest_about_work(kit: &Kit, project: &str, ticket: &str, run: &str) {
    let id = |got: &Got| got.ok()["id"].as_str().unwrap().to_string();
    let answered = |method: &str, route: &str, got: Got, ids: Ids| {
        let line = line_of(kit, method, route);
        check(kit, method, route, &got, &ids, &line);
    };
    let new = json!({ "project": project, "title": "a third", "body": "b", "effort": "small",
        "criteria": [{ "kind": "command", "run": "test -f x", "says": "x" }] });
    let made = kit.post("/api/v1/tickets", &new);
    let ids = vec![("ticket", id(&made))];
    answered("POST", "/api/v1/tickets", made, ids);

    let manifest = format!("/api/v1/projects/{project}/manifest");
    let read = kit.get(&manifest).ok();
    let text = format!("{}\n# a note\n", read["text"].as_str().unwrap());
    let saved = kit.post(
        &manifest,
        &json!({ "text": text, "version": read["version"] }),
    );
    let ids = vec![("ticket", id(&saved))];
    answered("POST", "/api/v1/projects/{id}/manifest", saved, ids);

    let start = format!("/api/v1/projects/{project}/pipelines/scan/start");
    let started = kit.post(&start, &json!({}));
    let ids = vec![("run", id(&started))];
    let route = "/api/v1/projects/{id}/pipelines/{pipeline}/start";
    answered("POST", route, started, ids);

    kit.tick();
    let schedules = kit.get("/api/v1/schedules").ok();
    let schedule = schedules["items"][0]["id"].as_str().unwrap();
    let again = kit.post(&format!("/api/v1/schedules/{schedule}/run"), &json!({}));
    let ids = vec![("run", id(&again))];
    answered("POST", "/api/v1/schedules/{id}/run", again, ids);

    // Lists name the ids of each thing in them.
    let runs = kit.get("/api/v1/runs?limit=200").ok();
    assert!(holds(&runs, run) && holds(&runs, ticket), "{runs}");
    let lines = kit.get(&format!("/api/v1/activity?ticket={ticket}"));
    let ids = vec![("ticket", ticket.to_string())];
    answered("GET", "/api/v1/activity", lines, ids.clone());

    kit.submit(Command::RecordIncident(Box::new(NewIncident {
        kind: IncidentKind::Stall,
        fingerprint: "ids".to_string(),
        summary: "Something stopped.".to_string(),
        detail: "A detail.".to_string(),
        subjects: vec![format!("ticket/{ticket}")],
        ticks: Some(ReplayRange {
            from_tick: 0,
            to_tick: 100,
        }),
    })));
    let list = kit.get("/api/v1/incidents").ok();
    assert!(holds(&list, ticket), "{list}");
    let mut todo = NewTicket::change(ProjectId::parse(project).unwrap(), "Buy a name", vec![]);
    todo.kind = NewKind::Todo;
    todo.assignee = Assignee::Human;
    let Reply::Created(todo) = kit.submit(Command::CreateTicket(Box::new(todo))) else {
        panic!("not filed");
    };
    let waiting = kit.get("/api/v1/needs-you?limit=200").ok();
    assert!(holds(&waiting, &todo.to_string()), "{waiting}");
    let incident = list["items"][0]["id"].as_str().unwrap();
    let replay = kit.get(&format!("/api/v1/incidents/{incident}/replay"));
    answered("GET", "/api/v1/incidents/{id}/replay", replay, ids.clone());
    let cleared = kit.post(&format!("/api/v1/incidents/{incident}/clear"), &json!({}));
    answered("POST", "/api/v1/incidents/{id}/clear", cleared, ids);
}
