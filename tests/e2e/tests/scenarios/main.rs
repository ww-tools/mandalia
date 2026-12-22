//! Milestone M5 in real containers, driven the way a person or a script drives the kernel.
//! `build/e2e.sh` builds the images and names them; without that every test returns at once.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod boxes;
mod chaos;
mod flows;
mod harness;
#[path = "../shared/program.rs"]
mod program;

use domain::model::attempt::{EnvDetail, Outcome};
use harness::{Options, World, scripted, suite, wait_until};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Duration;

const MINUTE: Duration = Duration::from_secs(60);
/// The changes ready to go while two hung checks hold all the room (spec 07, R1).
const WAITING: usize = 24;

fn environment_failures(records: &harness::Records, ticket: &str) -> Vec<EnvDetail> {
    records
        .outcomes(ticket)
        .into_iter()
        .filter_map(|o| match o {
            Outcome::Environment(why) => Some(why),
            Outcome::Ok
            | Outcome::Work(_)
            | Outcome::Budget
            | Outcome::Conflict
            | Outcome::Blocked(_) => None,
        })
        .collect()
}

/// Scenarios a and g: implemented, checked, reviewed and merged; and how the step ran.
/// The merge is on the forge inside the data folder, with no hosted service.
/// enforces: L8 L14
#[test]
fn a_change_is_merged_and_its_step_is_closed_in() {
    let Some(suite) = suite() else { return };
    // Before the installation is made, so that setting it up is watched too.
    let watch = harness::Watch::start();
    let world = World::start(&suite, "merge", &Options::default());
    world.script(
        "10-note",
        &json!({"ticket": "HI-1", "role": "implement", "script": {
            "wait_seconds": 6,
            "cost_micros": 250_000,
            "files": [["work/HI-1.txt", "a note from the practice agent\n"]],
            "commit": "add the first note",
            "ending": scripted::done("Added a note."),
        }}),
    );
    let id = world.file("Add a note");
    assert_eq!(id, "HI-1");

    // g: what the running step's container is.
    let step = wait_until("a step container", MINUTE, || world.steps(Some(&id)).pop());
    let seen = harness::docker(&[
        "inspect",
        "--format",
        "{{.Image}} {{.HostConfig.NetworkMode}} {{.Config.User}}",
        &step,
    ]);
    println!("g: step container image, network and user: {}", seen.trim());
    assert_eq!(seen.trim(), format!("{} none 1000:1000", suite.step_image));

    let shown = world.published(&id, 3 * MINUTE);
    let commit = shown["merged_commit"].as_str().unwrap().to_string();
    let main = world.repo_git(&["log", "--format=%H %s", "main"]);
    assert!(main.contains(&commit), "{main}");
    world.merged_once(&["add the first note".to_string()]);
    assert_eq!(
        world.repo_git(&["show", "main:work/HI-1.txt"]),
        "a note from the practice agent\n"
    );
    let timeline: Vec<&str> = shown["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["sentence"].as_str())
        .collect();
    for sentence in ["The work was reviewed.", "Work was published."] {
        assert!(timeline.contains(&sentence), "{timeline:?}");
    }
    assert_eq!(shown["cost"]["amount"].as_f64(), Some(0.25), "{shown}");
    let first = shown["attempts"][0]["id"].as_str().unwrap();
    let log = world.get(&format!("/api/v1/attempts/{first}/log"));
    let text = log["text"].as_str().unwrap();
    assert!(
        text.contains("the practice agent has done its work"),
        "{text:?}"
    );
    let roles: Vec<&str> = shown["attempts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| a["role"].as_str())
        .collect();
    assert_eq!(roles, ["Builder", "Reviewer"], "{shown}");
    println!(
        "a: {id} published as {commit}; {} timeline lines; cost {}; log {} bytes",
        timeline.len(),
        shown["cost"]["amount"],
        text.len()
    );

    // g: every container the worker made, and nothing fetched or built by anyone.
    let seen = watch.stop();
    let label = format!("{}.instance", domain::names::PRODUCT);
    let made: Vec<&Value> = seen
        .iter()
        .filter(|e| e["Type"] == "container" && e["Action"] == "create")
        .filter(|e| e["Actor"]["Attributes"][&label] == world.name.as_str())
        .collect();
    let images: BTreeSet<&str> = made.iter().filter_map(|e| e["from"].as_str()).collect();
    println!("g: {} step containers made from {images:?}", made.len());
    assert!(made.len() >= 4, "{made:?}");
    assert_eq!(images, BTreeSet::from([suite.step_image.as_str()]));

    // The checks and the reviewer's step run offline too, not only the builder's: each
    // container was joined to the engine's "none" network and to nothing else.
    let ids: BTreeSet<&str> = made
        .iter()
        .filter_map(|e| e["Actor"]["ID"].as_str())
        .collect();
    let mut offline = BTreeSet::new();
    for e in seen
        .iter()
        .filter(|e| e["Type"] == "network" && e["Action"] == "connect")
    {
        let of = &e["Actor"]["Attributes"];
        let Some(id) = of["container"].as_str().filter(|id| ids.contains(id)) else {
            continue;
        };
        assert_eq!(of["name"], "none", "{e}");
        offline.insert(id);
    }
    println!(
        "g: {} of {} step containers seen with no network",
        offline.len(),
        ids.len()
    );
    assert_eq!(offline, ids, "every step container is accounted for");
    let fetched: Vec<&Value> = seen
        .iter()
        .filter(|e| e["Type"] == "image")
        .filter(|e| ["pull", "import", "load", "tag"].contains(&e["Action"].as_str().unwrap_or("")))
        // Another check on this computer may be naming its own build room or test image meanwhile.
        .filter(|e| {
            let name = e["Actor"]["Attributes"]["name"].as_str().unwrap_or("");
            let of_another_test = name.starts_with("e2e-") && !name.starts_with(&world.name);
            !name.starts_with("mandalia-toolchain") && !of_another_test
        })
        .collect();
    println!(
        "g: images pulled, loaded or built meanwhile: {}",
        fetched.len()
    );
    assert!(fetched.is_empty(), "{fetched:?}");
}

/// Scenario b.
/// enforces: L7
#[test]
fn a_killed_step_container_is_not_the_tickets_fault() {
    let Some(suite) = suite() else { return };
    let mut world = World::start(&suite, "step-killed", &Options::default());
    world.script("10-slow", &scripted::slow("HI-1", 10));
    let id = world.file("A note, slowly");
    let step = wait_until("a step container", MINUTE, || world.steps(Some(&id)).pop());
    harness::docker(&["kill", &step]);
    world.published(&id, 4 * MINUTE);
    world.merged_once(&[format!("note for {id}")]);
    let records = world.stop_and_read();
    let failures = environment_failures(&records, &id);
    println!(
        "b: {id} published; environment failures {failures:?}; work failures {}",
        records.work_failures(&id)
    );
    assert!(!failures.is_empty(), "{:?}", records.outcomes(&id));
    assert_eq!(records.work_failures(&id), 0);
    records.sound(&[&id]);
}

/// Scenario c.
#[test]
fn a_killed_kernel_converges_and_merges_once() {
    let Some(suite) = suite() else { return };
    let mut world = World::start(&suite, "kernel-killed", &Options::default());
    world.script("10-slow-1", &scripted::slow("HI-1", 8));
    // Longer than the kernel is away, so that its step is still running at the restart.
    world.script("10-slow-2", &scripted::slow("HI-2", 45));
    let ids = [world.file("First note"), world.file("Second note")];
    let [quick, slow] = ids
        .each_ref()
        .map(|id| wait_until("a step container", MINUTE, || world.steps(Some(id)).pop()));
    world.kill_kernel();
    // One agent commits with nobody there to hear of it; the other has not got that far.
    wait_until("the first agent to end", MINUTE, || {
        (!world.steps(None).contains(&quick)).then_some(())
    });
    assert!(world.steps(None).contains(&slow), "both agents ended");
    world.start_kernel();
    // The restarted worker stops what was left, so it cannot write any more. The limit is
    // well inside what the agent still had to wait, so its own end does not pass for this.
    let soon = Duration::from_secs(20);
    wait_until("the lost step to be stopped", soon, || {
        (!world.steps(None).contains(&slow)).then_some(())
    });
    for id in &ids {
        world.published(id, 4 * MINUTE);
    }
    let notes = ids.each_ref().map(|id| format!("note for {id}"));
    world.merged_once_after_a_loss(&notes);
    // The repeated step began from the lost attempt's commit (its own commit is the empty
    // one), and the attempt that was stopped left none.
    let history = world.repo_git(&["log", "--format=%s", "main"]);
    for (note, commits) in notes.iter().zip([2, 1]) {
        let found = history.lines().filter(|l| l == note).count();
        assert_eq!(found, commits, "{history}");
    }
    let records = world.stop_and_read();
    for id in &ids {
        let failures = environment_failures(&records, id);
        println!(
            "c: {id} published; merges recorded {}; environment failures {failures:?}",
            records.merges(id),
        );
        // Without one the kill came after the step had ended, and nothing is shown.
        assert!(!failures.is_empty(), "{:?}", records.outcomes(id));
        assert_eq!(records.work_failures(id), 0);
    }
    records.sound(&[&ids[0], &ids[1]]);
}

/// Scenario d.
/// enforces: L9
#[test]
fn a_killed_remote_worker_converges_and_merges_once() {
    let Some(suite) = suite() else { return };
    let mut world = World::start(&suite, "worker-killed", &Options::remote());
    world.script("10-slow", &scripted::slow("HI-1", 10));
    let id = world.file("A note from far away");
    wait_until("a step container", MINUTE, || world.steps(Some(&id)).pop());
    // The worker has a volume of its own and nothing of the kernel's: it works from the code
    // it fetched.
    let worker = world.worker_name();
    let volumes = harness::docker(&[
        "inspect",
        "--format",
        "{{range .Mounts}}{{.Name}} {{end}}",
        &worker,
    ]);
    let volumes: Vec<&str> = volumes.split_whitespace().collect();
    assert_eq!(volumes, [format!("{}-worker-data", world.name)]);
    let look = "test -d /data/repos/hello.git && test ! -e /data/db";
    harness::docker(&["exec", &worker, "sh", "-c", look]);
    // The worker's key is in nothing a step is given, and in nothing that is written out.
    let key = harness::docker(&["exec", &worker, "cat", "/data/worker-token"]);
    let key = key.trim();
    assert!(key.len() > 16, "no key to look for");
    let step = world.steps(Some(&id));
    let step = step.first().expect("the step is still running");
    let given = harness::docker(&["inspect", step]);
    assert!(!given.contains(key), "a step container was given the key");
    let seen = "grep -r -l -F -f /data/worker-token /data --exclude=worker-token || true";
    let held = harness::docker(&["exec", &worker, "sh", "-c", seen]);
    assert_eq!(held.trim(), "", "files of the worker hold the key");
    for name in [&worker, &world.name.clone()] {
        // The program writes to both streams.
        let logs = std::process::Command::new("docker")
            .args(["logs", name])
            .output()
            .unwrap();
        for stream in [logs.stdout, logs.stderr] {
            let text = String::from_utf8_lossy(&stream);
            assert!(!text.contains(key), "{name} wrote the key in its log");
        }
    }
    world.kill_worker();
    std::thread::sleep(Duration::from_secs(3));
    world.start_worker();
    world.published(&id, 5 * MINUTE);
    world.merged_once_after_a_loss(&[format!("note for {id}")]);
    let records = world.stop_and_read();
    let failures = environment_failures(&records, &id);
    println!(
        "d: {id} published; merges recorded {}; environment failures {failures:?}",
        records.merges(&id)
    );
    assert!(!failures.is_empty(), "{:?}", records.outcomes(&id));
    assert_eq!(records.work_failures(&id), 0);
    records.sound(&[&id]);
}

/// The system's own stop signal (`docker stop`) ends the worker and the kernel within
/// seconds and with code 0 while a step is running, and the next start finishes the work.
#[test]
fn a_stopped_kernel_and_worker_end_cleanly_and_the_next_start_goes_on() {
    let Some(suite) = suite() else { return };
    let mut world = World::start(&suite, "stopped", &Options::remote());
    world.script("10-slow", &scripted::slow("HI-1", 15));
    let id = world.file("A note, with a break");
    wait_until("a step container", MINUTE, || world.steps(Some(&id)).pop());
    let worker = world.worker_name();
    for name in [&worker, &world.name.clone()] {
        let (code, took) = world.docker_stop(name);
        println!(
            "stop: {name} ended with {code} after {} ms",
            took.as_millis()
        );
        assert_eq!(code, "0", "{name}");
        assert!(took < Duration::from_secs(10), "{name}: {took:?}");
    }
    let said = harness::docker(&["logs", &world.name]);
    assert!(said.contains("serve stopped"), "{said}");
    world.start_kernel();
    world.start_worker();
    world.published(&id, 5 * MINUTE);
    world.merged_once(&[format!("note for {id}")]);
    let records = world.stop_and_read();
    records.sound(&[&id]);
}

/// Scenario e.
#[test]
fn r01_checks_that_hang_are_stopped_and_give_their_room_back() {
    let Some(suite) = suite() else { return };
    let options = Options {
        env: vec![
            ("RUNNER__BUILTIN__CAPACITY", "2"),
            ("TIMEOUTS__COMMAND_SILENCE_SECONDS", "20"),
            ("LIMITS__PER_PROJECT", "4"),
        ],
        ..Options::default()
    };
    let mut world = World::start(&suite, "hang", &options);
    for id in ["HI-1", "HI-2"] {
        world.script(&format!("10-{id}"), &scripted::hanging_check(id));
    }
    let hung = [world.file("Hangs one"), world.file("Hangs two")];
    // Both checks are running and silent: the step after the agent's.
    let first: Vec<String> = hung
        .iter()
        .map(|id| {
            wait_until("a check that hangs", 2 * MINUTE, || {
                let attempts = world.ticket(id)["attempts"].clone();
                let checking = attempts.get(1)?["state"] == "running";
                checking.then(|| world.steps(Some(id)).pop()).flatten()
            })
        })
        .collect();
    let ready: Vec<String> = (1..=WAITING)
        .map(|n| world.file(&format!("Waits, number {n}")))
        .collect();
    let distinct: BTreeSet<&String> = ready.iter().collect();
    assert_eq!(distinct.len(), WAITING, "{ready:?}");
    std::thread::sleep(Duration::from_secs(3));
    for id in &ready {
        let attempts = &world.ticket(id)["attempts"];
        assert_eq!(
            attempts.as_array().map(Vec::len),
            Some(0),
            "no room yet: {attempts}"
        );
    }
    for (id, container) in hung.iter().zip(&first) {
        wait_until("the hung check to be stopped", 2 * MINUTE, || {
            let ended = world.ticket(id)["attempts"][1]["state"] == "failed";
            (ended && !world.steps(Some(id)).contains(container)).then_some(())
        });
    }
    for id in &hung {
        world.post(&format!("/api/v1/tickets/{id}/cancel"), None);
    }
    let since = std::time::Instant::now();
    wait_until("every waiting change published", 15 * MINUTE, || {
        ready
            .iter()
            .all(|id| world.ticket(id)["stage"] == "published")
            .then_some(())
    });
    println!(
        "e: {WAITING} waiting changes published in {} s",
        since.elapsed().as_secs()
    );
    let records = world.stop_and_read();
    for id in &hung {
        let failures = environment_failures(&records, id);
        println!(
            "e: {id} hung check ended as {failures:?}; work failures {}",
            records.work_failures(id)
        );
        assert!(
            failures.contains(&EnvDetail::TimeoutInfra),
            "{:?}",
            records.outcomes(id)
        );
        assert_eq!(records.work_failures(id), 0);
    }
    for id in &ready {
        assert_eq!(records.work_failures(id), 0, "{id}");
    }
    println!("e: all {WAITING} were published once the room came back");
    let ready: Vec<&str> = ready.iter().map(String::as_str).collect();
    records.sound(&ready);
}

/// Scenario f, first half.
#[test]
fn r10_a_cancelled_step_loses_its_folder_but_not_its_commits() {
    let Some(suite) = suite() else { return };
    let options = Options {
        env: vec![("TIMEOUTS__WORKSPACE_GRACE_SECONDS", "5")],
        ..Options::default()
    };
    let world = World::start(&suite, "cancel-keeps", &options);
    world.script("10-hang", &scripted::commits_and_hangs("HI-1"));
    let id = world.file("Never finished");
    let folder = format!("/data/work/hello/{id}");
    wait_until("the commit in the work folder", MINUTE, || {
        let log = world.try_exec(&[
            "git",
            "-c",
            "safe.directory=*",
            "-C",
            &folder,
            "log",
            "--format=%H %s",
            "-1",
        ])?;
        log.contains("unpushed work").then_some(())
    });
    let commit = world.exec(&[
        "git",
        "-c",
        "safe.directory=*",
        "-C",
        &folder,
        "rev-parse",
        "HEAD",
    ]);
    let commit = commit.trim();
    world.post(&format!("/api/v1/tickets/{id}/cancel"), None);
    wait_until("the container to stop", MINUTE, || {
        world.steps(Some(&id)).is_empty().then_some(())
    });
    wait_until("the work folder to go", 2 * MINUTE, || {
        world.try_exec(&["test", "!", "-e", &folder]).map(|_| ())
    });
    let salvaged = world.repo_git(&[
        "for-each-ref",
        "--contains",
        commit,
        "--format=%(refname)",
        "refs/salvage",
    ]);
    println!(
        "f (R10): folder {folder} is gone; commit {commit} is under {}",
        salvaged.trim()
    );
    assert!(salvaged.contains("refs/salvage/"), "{salvaged:?}");
    let main = world.repo_git(&["log", "--format=%s", "main"]);
    assert!(!main.contains("unpushed work"), "{main}");
}

/// Scenario f, second half.
#[test]
fn r11_cancelling_one_of_four_stops_exactly_one_container() {
    let Some(suite) = suite() else { return };
    let options = Options {
        env: vec![("LIMITS__PER_PROJECT", "4")],
        ..Options::default()
    };
    let world = World::start(&suite, "cancel-one", &options);
    let ids: Vec<String> = (1..=4).map(|n| format!("HI-{n}")).collect();
    for id in &ids {
        world.script(&format!("10-{id}"), &scripted::commits_and_hangs(id));
    }
    for id in &ids {
        assert_eq!(&world.file(&format!("Stays busy, {id}")), id);
    }
    let before = wait_until("four step containers", 2 * MINUTE, || {
        let now: BTreeSet<String> = world.steps(None).into_iter().collect();
        (now.len() == 4).then_some(now)
    });
    let target = world.steps(Some("HI-2"));
    assert_eq!(target.len(), 1);
    world.post("/api/v1/tickets/HI-2/cancel", None);
    wait_until("the cancelled container to stop", MINUTE, || {
        world.steps(Some("HI-2")).is_empty().then_some(())
    });
    std::thread::sleep(Duration::from_secs(20));
    let after: BTreeSet<String> = world.steps(None).into_iter().collect();
    let gone: Vec<&String> = before.difference(&after).collect();
    println!(
        "f (R11): {} containers before, {} after; stopped {gone:?}",
        before.len(),
        after.len()
    );
    assert_eq!(gone, target.iter().collect::<Vec<_>>());
    assert!(after.is_subset(&before), "{after:?}");
}
