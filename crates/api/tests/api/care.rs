//! Backups, the doctor and setup's steps.

use crate::support::Kit;
use domain::command::Command;
use domain::policy::Policy;
use serde_json::{Value, json};

fn check(kit: &Kit, id: &str) -> Value {
    kit.get("/api/v1/doctor").ok()["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .cloned()
        .unwrap()
}

fn repair(kit: &Kit, id: &str) -> crate::support::Got {
    kit.post(&format!("/api/v1/doctor/{id}/repair"), &json!({}))
}

#[test]
fn the_heartbeat_names_each_part_of_the_last_regular_check() {
    let kit = Kit::new();
    kit.tick();
    let beat = kit.get("/api/v1/heartbeat").ok();
    assert!(beat["last_tick_at"].is_string(), "{beat}");
    assert_eq!(beat["tick_seconds"], Policy::default().limits.tick_seconds);
    let phases = beat["phases"].as_array().unwrap();
    assert_eq!(phases.len(), engine::Phase::ALL.len(), "{beat}");
    assert_eq!(phases[0]["name"], "Starting the regular check");
    for part in phases {
        assert_eq!(part["state"], "ok", "{part}");
        assert_eq!(part["last_at"], beat["last_tick_at"]);
    }
}

#[test]
fn doctor_names_what_differs_and_repairs_without_changing_a_choice() {
    let kit = Kit::new();
    kit.tick();
    assert_eq!(check(&kit, "settings")["state"], "ok");
    assert_eq!(check(&kit, "settings-running")["state"], "ok");
    assert_eq!(check(&kit, "work")["state"], "ok");
    let mut policy = Policy::default();
    policy.limits.max_parallel = 9;
    kit.submit(Command::SetPolicy(Box::new(policy)));
    let drift = check(&kit, "settings-running");
    assert_eq!(drift["state"], "fail");
    assert!(
        drift["message"]
            .as_str()
            .unwrap()
            .contains("limits.max_parallel")
    );
    assert!(!drift["repair"]["effect"].as_str().unwrap().is_empty());
    let file = std::fs::read_to_string(kit.dir.join("data/config.toml")).unwrap();
    assert_eq!(repair(&kit, "settings-running").ok()["state"], "ok");
    assert_eq!(
        std::fs::read_to_string(kit.dir.join("data/config.toml")).unwrap(),
        file
    );

    assert_eq!(check(&kit, "backups")["state"], "warn");
    assert_eq!(repair(&kit, "backups").ok()["state"], "ok");
    assert_eq!(repair(&kit, "engine").status, 404);
    assert_eq!(repair(&kit, "nothing").status, 404);
    let about = kit.get("/api/v1/about").ok();
    let report = kit.get("/api/v1/doctor").ok();
    assert_eq!(about["checks"], report["checks"]);

    std::fs::write(
        kit.dir.join("data/config.toml"),
        "[[forge]]\nid = \"local\"\nkind = \"local\"\ntoken = \"secret:forge.local.token\"\n",
    )
    .unwrap();
    let keys = check(&kit, "credentials");
    assert_eq!(keys["state"], "fail");
    assert!(
        keys["message"]
            .as_str()
            .unwrap()
            .contains("forge.local.token")
    );
}

fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn backups_are_proven_and_a_restore_is_done_at_the_next_start() {
    let kit = Kit::new();
    let project = kit.project();
    let made = kit.post("/api/v1/backups", &json!({})).ok();
    assert_eq!(made["kind"], "manual");
    assert_eq!(made["verified"], true);
    assert!(made["size_bytes"].as_u64().unwrap() > 0);
    let id = made["id"].as_str().unwrap();
    let list = kit.get("/api/v1/backups").ok();
    assert_eq!(list["items"][0]["id"], id);
    assert!(!kit.dir.join("data/scratch-verify").exists());
    kit.ticket(&project, "made after the backup");
    assert_eq!(
        kit.post("/api/v1/backups/nothing/restore", &json!({}))
            .status,
        404
    );
    let answer = kit
        .post(&format!("/api/v1/backups/{id}/restore"), &json!({}))
        .ok();
    assert_eq!(answer["restart_needed"], true);
    assert_eq!(kit.engine.read(|s| s.tickets().len()), 1, "not while open");

    // The next start, on a copy of the data root as the stopped program would leave it.
    let root = kit.dir.join("next-start");
    copy(&kit.dir.join("data"), &root);
    let plan = api::prepare_start(&root, &[], domain::time::Time::EPOCH).unwrap();
    assert_eq!(plan.restored.as_deref(), Some(id));
    assert_eq!(plan.restore_failed, None);
    let store = store::Store::open(&root, store::Options::default()).unwrap();
    drop(store);
    let aside = std::fs::read_dir(root.join("db"))
        .unwrap()
        .filter_map(Result::ok)
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("before-restore-")
        })
        .expect("the replaced records are kept");
    assert!(aside.path().join(store_file(&root)).is_file());
    let again = api::prepare_start(&root, &[], domain::time::Time::EPOCH).unwrap();
    assert_eq!(again.restored, None, "the request is carried out once");
}

fn store_file(root: &std::path::Path) -> std::ffi::OsString {
    store::Layout::new(root)
        .db_file
        .file_name()
        .unwrap()
        .to_owned()
}

#[test]
fn setup_does_the_steps_it_can_and_says_which_it_cannot() {
    let kit = Kit::new();
    let start = kit.get("/api/v1/setup").ok();
    assert_eq!(start["first_run"], true);
    assert_eq!(start["current"], "runtime");
    let send = |step: &str, body: Value| kit.post(&format!("/api/v1/setup/{step}"), &body);
    for (step, action) in [
        ("forge", "add_connection"),
        ("forge", "probe"),
        ("prove", "start"),
        ("prove", "live_run"),
    ] {
        let got = send(step, json!({ "step": step, "action": action }));
        assert_eq!(
            (got.status, got.code().as_str()),
            (501, "not_available_yet"),
            "{step} {action}"
        );
    }
    assert_eq!(send("runtime", json!({ "action": "confirm" })).status, 400);
    assert_eq!(send("nothing", json!({ "action": "skip" })).status, 404);
    let runners = send("runners", json!({ "action": "confirm", "capacity": 3 })).ok();
    assert_eq!(runners["steps"][2]["status"]["state"], "done");
    assert_eq!(
        kit.get("/api/v1/config").ok()["values"]["runner.builtin.capacity"],
        3
    );
    let added = send(
        "project",
        json!({ "action": "add", "source": { "kind": "folder", "path": kit.folder("demo") } }),
    )
    .ok();
    assert_eq!(added["steps"][3]["status"]["state"], "done");
    assert_eq!(kit.engine.read(|s| s.projects().len()), 1);
    for step in ["runtime", "forge", "prove"] {
        send(step, json!({ "action": "skip" })).ok();
    }
    // Leaving out a step that is already done does not undo it.
    let kept = send("runners", json!({ "action": "skip" })).ok();
    assert_eq!(kept["steps"][2]["status"]["state"], "done");
    let end = kit.get("/api/v1/setup").ok();
    assert_eq!(end["first_run"], false);
    assert!(end["current"].is_null());
}
