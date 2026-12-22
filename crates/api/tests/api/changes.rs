//! What a request changed, and stopping the use of a project.

use crate::support::{As, Kit};
use crate::worker::{Worker, agent_report};
use adapters::repos::{Repos, Source};
use domain::command::{Command as Kernel, NewKind, NewTicket, Report};
use domain::names::{MANIFEST_DIR, PROJECT_MANIFEST};
use domain::output::{AgentClaim, AgentOutput, PerformOutput};
use domain::types::ProjectId;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

const CANARY: &str = "canary-key-in-a-change-31";

fn git(folder: &Path, args: &[&str]) {
    let done = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "user.name=t", "-c", "user.email=t@localhost"])
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "{args:?}");
}

#[test]
fn a_change_is_shown_without_the_keys_in_it() {
    let kit = Kit::new();
    let project = kit.project();
    let id = kit.ticket(&project, "add a page")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let path = format!("/api/v1/tickets/{id}/diff");
    assert_eq!(kit.get(&path).ok()["files"], json!([]));

    let put = format!("/api/v1/secrets/{}", "forge.local.token");
    kit.request("PUT", &put, &As::Admin, &[], CANARY.as_bytes())
        .ok();
    let code = kit.dir.join("code");
    std::fs::create_dir_all(&code).unwrap();
    git(&code, &["init", "-q", "-b", "main"]);
    git(&code, &["commit", "-q", "--allow-empty", "-m", "start"]);
    let data = kit.dir.join("data");
    let repos = Repos::new(&data, Duration::from_secs(60));
    let name = ProjectId::parse(&project).unwrap();
    repos.import(&name, &Source::Folder(code.clone())).unwrap();
    git(&code, &["checkout", "-q", "-b", &format!("t/{id}")]);
    std::fs::write(
        code.join("page.html"),
        format!("<script>{CANARY}</script>\n"),
    )
    .unwrap();
    git(&code, &["add", "page.html"]);
    git(&code, &["commit", "-q", "-m", "page"]);
    let bare = repos.bare(&name);
    git(&code, &["push", "-q", bare.to_str().unwrap(), "HEAD"]);

    let got = kit.get(&path);
    assert_eq!(got.headers.get("content-type"), Some("application/json"));
    let shown = got.ok();
    assert_eq!(shown["commit"], json!(null));
    assert_eq!(shown["files"][0]["path"], "page.html");
    let patch = shown["files"][0]["patch"].as_str().unwrap();
    assert!(patch.contains("+<script>[removed]</script>"), "{patch}");
}

#[test]
fn a_project_is_stopped_when_its_work_is_finished_and_its_folder_is_left_alone() {
    let kit = Kit::new();
    let project = kit.project();
    let folder = kit.get(&format!("/api/v1/projects/{project}")).ok()["folder"]
        .as_str()
        .unwrap()
        .to_string();
    let kept = Path::new(&folder).join("mine.txt");
    std::fs::write(&kept, "mine").unwrap();
    let ticket = kit.ticket(&project, "add a page");
    let path = format!("/api/v1/projects/{project}");
    let remove = || kit.request("DELETE", &path, &As::Admin, &[], b"");

    let refused = remove();
    assert_eq!(refused.status, 409);
    assert!(String::from_utf8_lossy(&refused.body).contains("1 request is not finished."));
    let cancel = format!("/api/v1/tickets/{}/cancel", ticket["id"].as_str().unwrap());
    kit.post(&cancel, &json!({})).ok();
    assert_eq!(remove().ok()["removed"], project.as_str());
    assert_eq!(remove().status, 404);
    assert_eq!(kit.get(&path).status, 404);
    assert_eq!(kit.get("/api/v1/projects").ok()["items"], json!([]));
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "mine");

    // Its short name stays its own, and a person is told whose it is.
    let other = kit.dir.join("folders/moved");
    std::fs::create_dir_all(other.join(MANIFEST_DIR)).unwrap();
    let text = "key = \"APP\"\n";
    std::fs::write(other.join(MANIFEST_DIR).join(PROJECT_MANIFEST), text).unwrap();
    let moved = json!({ "source": { "kind": "folder", "path": kit.folder("moved") } });
    let taken = kit.post("/api/v1/projects", &moved);
    assert!(String::from_utf8_lossy(&taken.body).contains("you stopped using"));

    let again = json!({ "source": { "kind": "folder", "path": folder } });
    let back = kit.post("/api/v1/projects", &again).ok();
    assert_eq!(back["id"], project.as_str());
}

fn performed(name: &str) -> Value {
    let result = AgentOutput::Perform(PerformOutput {
        claim: AgentClaim::Done,
        summary: "Wrote it.".to_string(),
        plain_summary: "The page is written.".to_string(),
        artifacts: vec![name.to_string()],
        questions: vec![],
        discovered: vec![],
    });
    serde_json::to_value(Report::Agent(Box::new(agent_report(Some(result), None)))).unwrap()
}

const PAGE: &[u8] = b"<script>alert(1)</script>";

/// A finished piece of work that left one file: the kit, the run and the file's hash.
fn a_run_with_a_file() -> (Kit, String, String) {
    let kit = Kit::new();
    let project = kit.project();
    let project = ProjectId::parse(&project).unwrap();
    let mut task = NewTicket::change(project, "write a page", vec![]);
    task.kind = NewKind::Task {
        artifact: "page.html".to_string(),
        review: false,
    };
    kit.submit(Kernel::CreateTicket(Box::new(task)));
    let worker = Worker::join(&kit);
    let work = worker.next();
    let attempt = work["attempt"].as_str().unwrap();
    let put = format!("/runner/v1/blob?attempt={attempt}");
    let hash = kit.request("PUT", &put, &worker.token, &[], PAGE).ok()["hash"].clone();
    let report = json!({ "runner": worker.id, "attempt": attempt, "report": performed("page.html"),
        "files": [{ "name": "page.html", "blob": hash }] });
    worker.post("/runner/v1/report", &report).ok();

    let run = work["run"].as_str().unwrap().to_string();
    let hash = hash.as_str().unwrap().to_string();
    (kit, run, hash)
}

#[test]
fn the_files_of_a_run_are_listed_and_never_served_as_a_page() {
    let (kit, run, hash) = a_run_with_a_file();
    let path = format!("/api/v1/runs/{run}/artifacts");
    let listed = kit.get(&path).ok();
    assert_eq!(listed["artifacts"][0]["name"], "page.html", "{listed}");
    assert_eq!(listed["artifacts"][0]["size_bytes"], PAGE.len());
    let got = kit.get(&format!("/api/v1/blobs/{hash}"));
    assert_eq!(got.body, PAGE);
    for (name, value) in [
        ("content-type", "application/octet-stream"),
        ("content-disposition", "attachment"),
        ("x-content-type-options", "nosniff"),
    ] {
        assert_eq!(got.headers.get(name), Some(value));
    }
}

#[test]
fn a_project_with_a_step_running_is_not_stopped() {
    let kit = Kit::new();
    let project = kit.project();
    let start = format!("/api/v1/projects/{project}/pipelines/scan/start");
    kit.post(&start, &json!({})).ok();
    let path = format!("/api/v1/projects/{project}");
    let refused = kit.request("DELETE", &path, &As::Admin, &[], b"");
    assert_eq!(refused.status, 409);
    let said = String::from_utf8_lossy(&refused.body);
    assert!(said.contains("Wait for them to finish"), "{said}");
    kit.get(&path).ok();
}

#[test]
fn a_run_says_how_many_of_its_files_are_gone() {
    let (kit, run, hash) = a_run_with_a_file();
    let path = format!("/api/v1/runs/{run}/artifacts");
    assert_eq!(kit.get(&path).ok()["left_out"], 0);
    let kept = kit.dir.join("data/blobs").join(&hash[..2]).join(&hash);
    std::fs::remove_file(kept).unwrap();
    let listed = kit.get(&path).ok();
    assert_eq!(listed["artifacts"], json!([]));
    assert_eq!(listed["left_out"], 1);
}
