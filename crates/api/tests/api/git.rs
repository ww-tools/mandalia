//! Who may reach the saved code over git and the stored files, decided from what the worker
//! holds (ADR 0014).

use crate::ids::{head, offer, workers_port};
use crate::support::{As, Got, Kit};
use crate::worker::{Worker, implemented};
use domain::command::Report;
use serde_json::{Value, json};

fn packet(name: &str) -> Vec<u8> {
    let line = format!(
        "{} {} {name}\0 report-status\n",
        "0".repeat(40),
        "1".repeat(40)
    );
    format!("{:04x}{line}0000", line.len() + 4).into_bytes()
}

fn look(kit: &Kit, who: &As, project: &str) -> Got {
    let path = format!("/runner/v1/git/{project}.git/info/refs?service=git-receive-pack");
    kit.request("GET", &path, who, &[], b"")
}

fn push(kit: &Kit, who: &As, project: &str, name: &str) -> Got {
    let path = format!("/runner/v1/git/{project}.git/git-receive-pack");
    let kind = [("content-type", "application/x-git-receive-pack-request")];
    kit.request("POST", &path, who, &kind, &packet(name))
}

fn empty_repository(kit: &Kit, project: &str) {
    let path = kit.dir.join(format!("data/repos/{project}.git"));
    let made = std::process::Command::new("git")
        .args(["init", "-q", "--bare", "-b", "main"])
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success());
}

#[test]
fn only_a_worker_with_work_in_the_project_reaches_its_code_and_only_its_branch() {
    let kit = Kit::new();
    let project = kit.project();
    empty_repository(&kit, &project);
    let worker = Worker::join(&kit);
    let idle = Worker::join(&kit);
    let who = &worker.token;
    // Registered, and holding nothing yet.
    assert_eq!(look(&kit, who, &project).status, 403);

    let ticket = kit.ticket(&project, "add a page");
    let ticket = ticket["id"].as_str().unwrap();
    let work = worker.next();
    let seen = look(&kit, who, &project);
    assert_eq!(seen.status, 200);
    assert_eq!(
        seen.headers.get("content-type"),
        Some("application/x-git-receive-pack-advertisement")
    );
    assert_eq!(look(&kit, &idle.token, &project).status, 403);
    assert_eq!(look(&kit, who, "another").status, 403);
    assert_eq!(look(&kit, &As::Admin, &project).status, 403);
    assert_eq!(look(&kit, &As::Nobody, &project).status, 401);

    let another = format!("refs/heads/t/{ticket}0");
    for name in ["refs/heads/main", another.as_str(), "refs/tags/x"] {
        assert_eq!(push(&kit, who, &project, name).status, 403, "{name}");
    }
    // Its own branch is let through to git, which misses the objects and says so.
    let mine = push(&kit, who, &project, &format!("refs/heads/t/{ticket}"));
    assert_eq!(mine.status, 200);

    let report =
        json!({ "runner": worker.id, "attempt": work["attempt"], "report": implemented() });
    worker.post("/runner/v1/report", &report).ok();
    assert_eq!(look(&kit, who, &project).status, 403, "the work has ended");
}

#[test]
fn a_worker_without_the_work_is_refused_before_its_upload_is_read() {
    let kit = Kit::new();
    let project = kit.project();
    empty_repository(&kit, &project);
    let holder = Worker::join(&kit);
    kit.ticket(&project, "add a page");
    let work = holder.next();
    let attempt = work["attempt"].as_str().unwrap();
    let idle = Worker::join(&kit);
    let As::Bearer(token) = &idle.token else {
        panic!("a worker has a token");
    };
    let who = format!("authorization: Bearer {token}\r\n");
    let big = 32 * 1024 * 1024;
    let port = workers_port(&kit);
    let git = |service: &str| format!("/runner/v1/git/{project}.git/{service}");
    for (method, path, status) in [
        ("POST", git("git-receive-pack"), 403),
        ("POST", git("git-upload-pack"), 403),
        ("PUT", format!("/runner/v1/blob?attempt={attempt}"), 403),
        ("PUT", "/runner/v1/blob?attempt=a-999".to_string(), 404),
        ("PUT", "/runner/v1/blob".to_string(), 400),
    ] {
        let before = kit.api().bytes_received();
        let request = head(method, &path, &who, big.min(8 * 1024 * 1024));
        assert_eq!(offer(port, &request, big), status, "{method} {path}");
        let read = kit.api().bytes_received() - before;
        assert!(read <= 64 * 1024, "{method} {path}: {read} bytes read");
    }
}

#[test]
fn an_address_cannot_name_anything_but_a_project() {
    let kit = Kit::new();
    let project = kit.project();
    empty_repository(&kit, &project);
    let worker = Worker::join(&kit);
    kit.ticket(&project, "add a page");
    worker.next();
    for name in [
        "..",
        "%2e%2e",
        "..%2F..%2Fsecrets.git",
        "%2F.git",
        &format!("..%2Frepos%2F{project}.git"),
        &format!("{project}.git%2F..%2F{project}.git"),
        &format!("{project}.git%00"),
        &project,
    ] {
        let path = format!("/runner/v1/git/{name}/info/refs?service=git-upload-pack");
        let got = kit.request("GET", &path, &worker.token, &[], b"");
        assert_eq!(got.status, 404, "{name}");
    }
}

/// What no other worker is told about a piece of work that is not its own.
fn says_nothing_of(body: &Value, work: &Value) {
    let text = body.to_string();
    for id in ["step", "run", "ticket"] {
        let value = format!("\"{}\"", work[id].as_str().unwrap());
        assert!(!text.contains(&value), "{id} in {text}");
    }
}

#[test]
fn a_worker_learns_nothing_about_the_work_of_another() {
    let kit = Kit::new();
    let project = kit.project();
    let holder = Worker::join(&kit);
    kit.ticket(&project, "add a page");
    let work = holder.next();
    let attempt = work["attempt"].as_str().unwrap();
    let other = Worker::join(&kit);
    let send = |method: &str, path: String, body: &[u8]| {
        kit.request(method, &path, &other.token, &[], body)
    };
    let body = |got: Got| serde_json::from_slice::<Value>(&got.body).unwrap();
    let beat = json!({ "runner": other.id, "running": [attempt], "progress": [] });
    let answer = other.post("/runner/v1/heartbeat", &beat).ok();
    assert_eq!(answer["unwanted"][0]["attempt"], work["attempt"]);
    says_nothing_of(&answer, &work);
    let report = json!({ "runner": other.id, "attempt": attempt, "report": implemented() });
    let answer = other.post("/runner/v1/report", &report).ok();
    assert_eq!(answer["accepted"], false);
    says_nothing_of(&answer, &work);
    for (method, path) in [
        ("POST", format!("/runner/v1/log?attempt={attempt}&offset=0")),
        ("PUT", format!("/runner/v1/blob?attempt={attempt}")),
        (
            "GET",
            format!("/runner/v1/blob/{}?attempt={attempt}", "0".repeat(64)),
        ),
    ] {
        let body_of: &[u8] = if method == "GET" { b"" } else { b"x" };
        let got = send(method, path, body_of);
        assert_eq!(got.status, 403);
        says_nothing_of(&body(got), &work);
    }
}

/// A pipeline whose second step takes the file of the first.
const TWO_STEPS: &str = r#"
[[pipeline]]
id = "pass"

  [[pipeline.step]]
  id = "make"
  executor = "command"
  run = "true"
  outputs = ["r.txt"]

  [[pipeline.step]]
  id = "use"
  needs = ["make"]
  executor = "command"
  run = "true"
  inputs = ["r.txt"]
"#;

#[test]
fn a_stored_file_is_fetched_only_by_the_work_that_takes_it() {
    let kit = Kit::new();
    let manifest = kit
        .dir
        .join("folders/demo")
        .join(domain::names::MANIFEST_DIR)
        .join(domain::names::PROJECT_MANIFEST);
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, format!("{text}{TWO_STEPS}")).unwrap();
    let project = kit.project();
    let start = format!("/api/v1/projects/{project}/pipelines/pass/start");
    kit.post(&start, &json!({})).ok();
    let worker = Worker::join(&kit);
    let first = worker.next();
    let attempt = first["attempt"].as_str().unwrap();
    let put = |bytes: &[u8]| {
        let path = format!("/runner/v1/blob?attempt={attempt}");
        let got = kit.request("PUT", &path, &worker.token, &[], bytes).ok();
        got["hash"].as_str().unwrap().to_string()
    };
    let (handed_on, unnamed) = (put(b"the file"), put(b"kept by the program"));
    let report = serde_json::to_value(Report::Command {
        exit_code: 0,
        outputs: Vec::new(),
    })
    .unwrap();
    let report = json!({ "runner": worker.id, "attempt": attempt, "report": report,
        "files": [{ "name": "r.txt", "blob": handed_on }] });
    assert_eq!(
        worker.post("/runner/v1/report", &report).ok()["accepted"],
        true
    );
    let second = worker.next();
    let now = second["attempt"].as_str().unwrap();
    let get = |hash: &str, attempt: &str| {
        let path = format!("/runner/v1/blob/{hash}?attempt={attempt}");
        kit.request("GET", &path, &worker.token, &[], b"").status
    };
    assert_eq!(get(&handed_on, now), 200);
    assert_eq!(get(&unnamed, now), 404, "a file no step of this run made");
    assert_eq!(get(&handed_on, attempt), 409, "that work has ended");
}
