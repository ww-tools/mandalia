//! The manifest is read again when `main` moves: through the real engine and store, with the
//! simulated forge holding the file.

use crate::runner::{Act, Rule, StepKind};
use crate::world::{World, gated_manifest};
use domain::command::{Command, Reply};
use domain::model::infra::IncidentState;
use domain::model::ticket::TicketState;
use domain::names::{MANIFEST_DIR, PROJECT_MANIFEST};
use domain::types::{GateId, ProjectId};

fn file_path() -> String {
    format!("{MANIFEST_DIR}/{PROJECT_MANIFEST}")
}

/// The manifest of `gated_manifest`, as a file, with one gate more.
fn file_with(extra: &str) -> String {
    let mut text = "key = \"APP\"\n".to_string();
    for (id, stage) in [
        ("lint", "fast"),
        ("tests", "full"),
        ("integration", "merge"),
        (extra, "fast"),
    ] {
        text.push_str(&format!(
            "[[gate]]\nid = \"{id}\"\nstage = \"{stage}\"\nrun = \"run-{id}\"\n"
        ));
    }
    text
}

fn has_gate(world: &World, project: &ProjectId, gate: &str) -> bool {
    let gate = GateId::parse(gate).unwrap();
    world.read(|s| s.project(project).unwrap().manifest.gate(&gate).is_some())
}

#[test]
fn a_changed_manifest_is_in_force_after_its_change_merges_even_over_a_restart() {
    let mut world = World::new(130);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "add a check");
    world.runner.script.push(
        Rule::times(
            StepKind::Implement,
            Act::Write(vec![(file_path(), file_with("extra"))]),
            1,
        )
        .for_ticket(&ticket),
    );
    world.until(60, "the change is merged", |w| {
        w.ticket_state(&ticket) == TicketState::Done
    });
    assert!(
        !has_gate(&world, &project, "extra"),
        "merged and not yet read"
    );

    world.restart();
    assert!(!has_gate(&world, &project, "extra"));
    world.tick();
    assert!(has_gate(&world, &project, "extra"));

    let next = world.ticket(&project, "work under the new check");
    world.tick();
    let gate = GateId::parse("extra").unwrap();
    assert!(world.read(|s| {
        s.runs()
            .values()
            .any(|r| r.ticket.as_ref() == Some(&next) && r.manifest.gate(&gate).is_some())
    }));
    world.converge(60);
}

/// enforces: R4
#[test]
fn r04_an_invalid_manifest_file_is_one_incident_the_old_one_is_kept_and_work_goes_on() {
    let mut world = World::new(131);
    let project = world.gated_project("app", "APP");
    let open = |w: &World| {
        w.read(|s| {
            s.incidents()
                .values()
                .filter(|i| {
                    i.state == IncidentState::Open && i.fingerprint.starts_with("manifest:")
                })
                .map(|i| i.fingerprint.clone())
                .collect::<Vec<_>>()
        })
    };
    world.outside_push(&project, &file_path(), "key = \"APP\"\n[[gate]]\nid = 3\n");
    world.tick();
    assert_eq!(open(&world), vec![format!("manifest:{project}")]);
    assert_eq!(
        world.read(|s| s.project(&project).unwrap().manifest.clone()),
        gated_manifest("APP"),
        "the old manifest is kept"
    );
    let ticket = world.ticket(&project, "still working");
    world.until(60, "the kernel still gets work done", |w| {
        w.ticket_state(&ticket) == TicketState::Done
    });

    let fixed = format!("surprise = true\n{}", file_with("extra"));
    world.outside_push(&project, &file_path(), &fixed);
    world.tick();
    assert_eq!(
        open(&world),
        Vec::<String>::new(),
        "it ends when the file is good"
    );
    assert!(has_gate(&world, &project, "extra"));
    assert_eq!(
        world.read(|s| s.project(&project).unwrap().manifest_warnings.len()),
        1
    );
}

/// The change that saves a setup file brings new checks into force the moment `main` moves,
/// which may be before the kernel has heard that its own merge worked.
#[test]
fn inv6_a_merge_waiting_for_the_forge_is_judged_by_the_checks_it_was_made_under() {
    let mut world = World::new(132);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "add a check");
    let merge = world.next_of(StepKind::Merge);
    world.finish(&merge, Act::Ok);
    let mut manifest = gated_manifest("APP");
    manifest.gates[2].id = GateId::parse("newer").unwrap();
    let reply = world.send(Command::SetManifest {
        project,
        manifest: Box::new(manifest),
    });
    assert_eq!(reply, Reply::Done);
    world.until(60, "the change is merged", |w| {
        w.ticket_state(&ticket) == TicketState::Done
    });
}

/// A run keeps the checks it started with (spec 06): the candidate is built and tried with
/// them, so the permit asks for them too, not for ones that came into force since.
#[test]
fn inv6_checks_that_change_mid_run_do_not_hold_up_its_merge() {
    let mut world = World::new(133);
    let project = world.gated_project("app", "APP");
    let ticket = world.ticket(&project, "add a check");
    let merge = world.next_of(StepKind::Merge);
    let mut manifest = gated_manifest("APP");
    manifest.gates[2].id = GateId::parse("newer").unwrap();
    let reply = world.send(Command::SetManifest {
        project,
        manifest: Box::new(manifest),
    });
    assert_eq!(reply, Reply::Done);
    world.finish(&merge, Act::Ok);
    world.until(60, "the change is merged", |w| {
        w.ticket_state(&ticket) == TicketState::Done
    });
}
