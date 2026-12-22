//! From a sentence to merged work, in real containers: the planner's and the setup's steps,
//! asked for over the api, and the built interface in a browser against the same kernel.

use crate::harness::{Options, World, scripted, suite, wait_until};
use domain::model::attempt::Outcome;
use domain::types::Role;
use serde_json::{Value, json};
use std::time::Duration;

const MINUTE: Duration = Duration::from_secs(60);

/// A rule for one kind of step that ends with this result.
fn answers(role: &str, seconds: u32, result: &Value) -> Value {
    json!({"role": role, "script": {
        "wait_seconds": seconds,
        "ending": {"result": result.to_string()},
    }})
}

fn request(title: &str, after: &[u32]) -> Value {
    json!({
        "title": title,
        "plain_summary": title,
        "body": "Add a small note.",
        "criteria": [{"kind": "command", "run": "sh check.sh", "says": "The checks pass."}],
        "effort": "small",
        "after": after,
    })
}

fn drafted(world: &World, id: &str) -> Value {
    wait_until("the draft to be ready", 3 * MINUTE, || {
        let draft = world.try_get(&format!("/api/v1/drafts/{id}"))?;
        assert_ne!(draft["state"], "failed", "{draft}");
        (draft["state"] == "ready").then_some(draft)
    })
}

/// The kernel is killed while the planner is at work, and again while a change is built.
#[test]
fn a_sentence_becomes_merged_changes_over_two_kernel_kills() {
    let Some(suite) = suite() else { return };
    let mut world = World::start(&suite, "draft", &Options::default());
    let plan = json!({"outcome": "draft", "requests": [
        request("Add the first note", &[]),
        request("Add the second note", &[0]),
    ]});
    world.script("10-plan", &answers("intake", 8, &plan));
    for id in ["HI-1", "HI-2"] {
        world.script(&format!("20-{id}"), &scripted::slow(id, 8));
    }
    let body = json!({"project": "hello", "text": "Add two small notes."});
    let made = world.post("/api/v1/drafts", Some(&body));
    assert_eq!(made["state"], "drafting", "{made}");
    let draft = made["id"].as_str().unwrap().to_string();

    wait_until("the planner's container", MINUTE, || {
        world.steps(None).pop()
    });
    world.kill_kernel();
    world.start_kernel();
    let ready = drafted(&world, &draft);
    assert_eq!(
        ready["requests"].as_array().map(Vec::len),
        Some(2),
        "{ready}"
    );

    let started = world.post(&format!("/api/v1/drafts/{draft}/start"), None);
    let ids: Vec<&str> = started["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["id"].as_str())
        .collect();
    assert_eq!(ids, ["HI-1", "HI-2"], "{started}");

    wait_until("the first change to be built", 2 * MINUTE, || {
        world.steps(Some("HI-1")).pop()
    });
    world.kill_kernel();
    world.start_kernel();
    for id in &ids {
        let shown = world.published(id, 5 * MINUTE);
        let reviewed = shown["attempts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["role"] == "Reviewer" && a["state"] == "succeeded");
        assert!(reviewed, "{id} was merged without a review: {shown}");
    }
    world.merged_once(
        &ids.iter()
            .map(|id| format!("note for {id}"))
            .collect::<Vec<_>>(),
    );
    let records = world.stop_and_read();
    for id in &ids {
        assert_eq!(records.work_failures(id), 0, "{:?}", records.outcomes(id));
    }
    // Without these the kills came between steps, and nothing is shown.
    let cut_off = |ticket: Option<&str>| {
        records.state.attempts().values().any(|a| {
            a.ticket.as_ref().map(ToString::to_string).as_deref() == ticket
                && matches!(a.outcome(), Some(Outcome::Environment(_)))
        })
    };
    assert!(cut_off(None), "the planner's step was not cut off");
    assert!(cut_off(Some("HI-1")), "the builder's step was not cut off");
    // The second change was planned to wait for the first: it was not begun before the first
    // had reached its review.
    let leased = |ticket: &str, role: Role| {
        records
            .state
            .attempts()
            .values()
            .filter(|a| a.role == Some(role))
            .filter(|a| a.ticket.as_ref().is_some_and(|t| t.to_string() == ticket))
            .map(|a| a.leased_at)
            .min()
            .unwrap_or_else(|| panic!("{ticket} has no {role:?} step"))
    };
    assert!(leased("HI-2", Role::Implement) > leased("HI-1", Role::Review));
    records.sound(&ids);
}

/// A project that says nothing about its checks is read, the proposal is used, and the next
/// change is checked the way it says.
#[test]
fn accepted_checks_are_in_force_for_the_next_change() {
    let Some(suite) = suite() else { return };
    let options = Options {
        no_checks: true,
        ..Options::default()
    };
    // With no setup file the project is called after its folder, and its changes HEL-n.
    let mut world = World::start(&suite, "onboard", &options);
    let proposal = json!({"image": suite.step_image, "checks": [
        {"id": "tests", "stage": "fast", "kind": "tests", "run": "sh check.sh",
         "what": "The notes are not empty."},
        {"id": "greeting", "stage": "fast", "kind": "lint", "run": "test -e greeting.sh && echo the greeting is there",
         "what": "The greeting is there."},
    ]});
    world.script("10-read", &answers("onboard", 2, &proposal));
    let onboard = "/api/v1/projects/hello/onboard";
    world.post(onboard, None);
    let ready = wait_until("the proposal", 3 * MINUTE, || {
        let shown = world.try_get(onboard)?;
        assert_ne!(shown["state"], "failed", "{shown}");
        (shown["state"] == "ready").then_some(shown)
    });
    let states: Vec<&str> = ready["checks"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["result"]["state"].as_str())
        .collect();
    assert_eq!(states, ["passes", "passes", "not_found"], "{ready}");

    // The practice agent copies the text into the file the request names.
    let mut text = ready["manifest"].as_str().unwrap().to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    world.script(
        "20-save",
        &json!({"ticket": "HEL-1", "role": "implement", "script": {
            "files": [[".mandalia/project.toml", text]],
            "commit": "save how the project is checked",
            "ending": scripted::done("Saved the setup."),
        }}),
    );
    let saving = world.post(&format!("{onboard}/accept"), None);
    assert_eq!(saving["id"], "HEL-1", "{saving}");
    world.published("HEL-1", 4 * MINUTE);
    assert_eq!(
        world.repo_git(&["show", "main:.mandalia/project.toml"]),
        text
    );
    wait_until("the setup to be read", MINUTE, || {
        let project = world.get("/api/v1/projects/hello");
        (project["onboarding"] == "accepted").then_some(())
    });

    world.script("30-note", &scripted::slow("HEL-2", 1));
    let id = world.file("A note, checked the new way");
    assert_eq!(id, "HEL-2");
    let shown = world.published(&id, 4 * MINUTE);
    let checks = shown["attempts"]
        .as_array()
        .unwrap()
        .iter()
        // The step no agent does: the checks, after the builder's work.
        .find(|a| a["role"].is_null())
        .unwrap_or_else(|| panic!("no checks ran: {shown}"));
    let attempt = checks["id"].as_str().unwrap();
    let log = world.get(&format!("/api/v1/attempts/{attempt}/log"));
    let said = log["text"].as_str().unwrap();
    // What each of the two accepted checks printed.
    for line in ["the checks passed", "the greeting is there"] {
        assert!(said.contains(line), "{said}");
    }
    world.merged_once(&[
        "save how the project is checked".to_string(),
        format!("note for {id}"),
    ]);
    let records = world.stop_and_read();
    records.sound(&["HEL-1", "HEL-2"]);
}

/// The interface the kernel serves, in the browser of the page tests: `web/browser/real.spec.ts`.
#[test]
fn the_built_interface_works_against_the_real_kernel() {
    let Some(suite) = suite() else { return };
    let world = World::start(&suite, "page", &Options::default());
    let plan = json!({"outcome": "draft", "requests": [request("Add a greeting note", &[])]});
    world.script("10-plan", &answers("intake", 2, &plan));
    // The first window is setup until every step is done or left out; the practice agent has
    // no account to connect.
    for step in ["runtime", "forge", "runners", "project", "prove"] {
        let skip = json!({"action": "skip"});
        world.post(&format!("/api/v1/setup/{step}"), Some(&skip));
    }
    let began = std::time::Instant::now();
    world.drive_page("real.config.ts");
    let took = began.elapsed();
    println!("the page: {} s", took.as_secs());
    assert!(took < 2 * MINUTE, "{took:?}");
    let shown = world.ticket("HI-1");
    assert_eq!(shown["stage"], "published", "{shown}");
    let commit = shown["merged_commit"].as_str().unwrap();
    let main = world.repo_git(&["log", "--format=%H", "main"]);
    assert!(main.contains(commit), "{commit} is not in {main}");
}
