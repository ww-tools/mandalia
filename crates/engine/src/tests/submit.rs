//! `submit`: the command is saved before the answer, a failed save leaves memory as the disk
//! is, a refusal passes through unchanged, and a repeated request key is answered once.

use super::fakes::{Rig, open_store};
use crate::error::EngineError;
use crate::record::same_bytes;
use domain::command::{Command, NewProject, NewTicket, RefusalCode, Reply};
use domain::output::Criterion;
use domain::types::{ForgeId, ProjectId, ProjectKey, TicketId};

pub(crate) fn add_project(id: &str, key: &str) -> Command {
    Command::AddProject(Box::new(NewProject {
        id: ProjectId::parse(id).unwrap(),
        key: ProjectKey::parse(key).unwrap(),
        name: id.to_string(),
        forge: ForgeId::parse("local").unwrap(),
        remote: None,
        default_branch: None,
        kernel_project: false,
        folder: None,
        manifest: None,
    }))
}

pub(crate) fn new_change(project: &str, title: &str) -> Command {
    Command::CreateTicket(Box::new(NewTicket::change(
        ProjectId::parse(project).unwrap(),
        title,
        vec![Criterion::Command {
            run: "true".to_string(),
            says: "it passes".to_string(),
        }],
    )))
}

#[test]
fn submit_saves_before_it_answers() {
    let rig = Rig::new("saves-first");
    let engine = rig.manual();
    assert_eq!(engine.submit(Command::Pause).unwrap(), Reply::Done);
    // Read the records with a second look at the same folder: the engine's own copy is not
    // consulted. The engine is stopped and dropped first, which is what releases the folder.
    drop(engine);
    let loaded = open_store(&rig.root).load().unwrap();
    assert!(loaded.is_paused());
}

#[test]
fn a_refusal_passes_through_unchanged_and_writes_nothing() {
    let rig = Rig::new("refusal");
    let engine = rig.manual();
    let before = engine.recent_inputs().len();
    let reply = engine
        .submit(Command::CancelTicket {
            ticket: TicketId::parse("APP-9").unwrap(),
        })
        .unwrap();
    let Reply::Refused(refusal) = reply else {
        panic!("not refused: {reply:?}")
    };
    assert_eq!(refusal.code, RefusalCode::UnknownTicket);
    assert_eq!(engine.recent_inputs().len(), before);
}

#[test]
fn a_failed_save_throws_the_state_away_at_every_statement() {
    let rig = Rig::new("save-fails");
    let engine = rig.manual();
    assert_eq!(
        engine.submit(add_project("app", "APP")).unwrap(),
        Reply::Done
    );
    // Learn how many statements a ticket's save has by doing one.
    assert!(matches!(
        engine.submit(new_change("app", "first")).unwrap(),
        Reply::Created(_)
    ));
    let statements = engine.read_store(|s| s.statements_in_last_persist());
    assert!(statements > 3, "{statements}");
    for n in 0..statements {
        engine.fail_save_at(Some(n));
        let err = engine
            .submit(new_change("app", &format!("ticket {n}")))
            .unwrap_err();
        assert!(
            matches!(err, EngineError::NotSaved(_)),
            "statement {n}: {err:?}"
        );
        engine.fail_save_at(None);
        // Memory is what the disk holds, whole.
        let (live, loaded) = (
            engine.read(Clone::clone),
            engine.read_store(|s| s.load().unwrap()),
        );
        assert!(
            live == loaded && same_bytes(&live, &loaded),
            "memory ran ahead of the disk when statement {n} failed"
        );
        assert_eq!(live.tickets().len(), 1, "statement {n}");
    }
    // The same request goes through once the disk works.
    assert!(matches!(
        engine.submit(new_change("app", "ticket 0")).unwrap(),
        Reply::Created(_)
    ));
    assert_eq!(engine.read(|s| s.tickets().len()), 2);
}

#[test]
fn the_same_request_key_is_answered_once_and_another_request_is_a_conflict() {
    let rig = Rig::new("keys");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    let first = engine
        .submit_keyed("k-1", new_change("app", "one"))
        .unwrap();
    let again = engine
        .submit_keyed("k-1", new_change("app", "one"))
        .unwrap();
    assert_eq!(first, again);
    assert_eq!(engine.read(|s| s.tickets().len()), 1);
    let other = engine.submit_keyed("k-1", new_change("app", "two"));
    assert!(matches!(other, Err(EngineError::KeyConflict)), "{other:?}");
    assert_eq!(engine.read(|s| s.tickets().len()), 1);
}

#[test]
fn the_state_is_the_same_after_a_restart() {
    let rig = Rig::new("restart");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    engine.submit(new_change("app", "one")).unwrap();
    engine.tick();
    engine.tick();
    let live = engine.read(Clone::clone);
    drop(engine);
    let again = rig.manual();
    assert!(again.read(|s| same_bytes(s, &live)));
}

/// A fault in the rules that stops a command half way (the domain promises it never does, and
/// the engine must not take the promise on trust): memory is read back from the disk, the
/// caller is told nothing was done, one incident is kept, and the engine goes on.
#[test]
fn a_command_that_stops_half_way_leaves_memory_as_the_disk_is() {
    let rig = Rig::new("command-panics");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    engine.panic_in_next_command();
    let err = engine.submit(new_change("app", "never made")).unwrap_err();
    assert!(matches!(err, EngineError::Interrupted), "{err:?}");
    assert!(err.plain().ends_with('.'));
    // The half-done change (a pause) did not stay in memory, and nothing was made.
    let (live, loaded) = (
        engine.read(Clone::clone),
        engine.read_store(|s| s.load().unwrap()),
    );
    assert!(!live.is_paused());
    assert_eq!(live.tickets().len(), 0);
    assert!(same_bytes(&live, &loaded) || live.incidents().len() == 1);
    assert_eq!(
        engine.read(|s| s
            .incidents()
            .values()
            .filter(|i| i.fingerprint == "fault:command")
            .count()),
        1
    );
    // The engine goes on, and a restart sees the same.
    assert!(matches!(
        engine.submit(new_change("app", "made")).unwrap(),
        Reply::Created(_)
    ));
    drop(engine);
    let again = rig.manual();
    assert_eq!(again.read(|s| s.tickets().len()), 1);
    assert!(!again.read(|s| s.is_paused()));
}
