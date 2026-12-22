//! (f) Replay: one incident is injected, the log is recorded, replayed, and saved under
//! `scenarios/` as a scenario that a test replays on every run (build plan 2.11).
//!
//! Setting `SAVE_SCENARIOS=1` writes the files again; the files are checked in.

use crate::scenario::{Scenario, folder};
use crate::world::World;
use domain::command::Command;
use engine::{FailMode, Phase, same_bytes};

fn record(world: &World, name: &str, what: &str, incident: &str) -> Scenario {
    let rows = world.engine().recent_inputs();
    let live = world.read(Clone::clone);
    Scenario::record(name, what, incident, &rows, &live).expect("the run records")
}

/// A phase of the tick fails once, in the middle of ordinary work.
fn phase_failure() -> Scenario {
    let mut world = World::new(2001);
    let project = world.project("app", "APP", false);
    world.ticket(&project, "first job");
    world.ticket(&project, "second job");
    world.tick();
    world
        .engine()
        .fail_phase(Some((Phase::Advance, FailMode::Panic)));
    world.tick();
    world.engine().fail_phase(None);
    world.tick();
    world.tick();
    assert_eq!(
        world.incidents_named("phase:advance"),
        1,
        "{:?}",
        world.incident_fingerprints()
    );
    record(
        &world,
        "a-failing-phase-makes-one-incident",
        "One phase of the tick fails once; the kernel notes it and goes on.",
        "phase:advance",
    )
}

/// A ready ticket is held for no reason (the test hook), and nothing says why.
fn stuck_hold() -> Scenario {
    let mut world = World::new(2002);
    let project = world.project("app", "APP", false);
    let ticket = world.ticket(&project, "stuck for ever");
    world.send(Command::InjectStuckHold { ticket });
    for _ in 0..4 {
        world.tick();
    }
    assert_eq!(
        world.incidents_named("stall"),
        1,
        "{:?}",
        world.incident_fingerprints()
    );
    record(
        &world,
        "a-ticket-held-for-no-reason-makes-a-stall-incident",
        "A ready ticket is held with no reason; within three ticks there is a stall incident.",
        "stall",
    )
}

fn made() -> Vec<Scenario> {
    vec![phase_failure(), stuck_hold()]
}

#[test]
fn a_recorded_run_replays_to_the_same_state_byte_for_byte() {
    for scenario in made() {
        let played = scenario.play().expect("it plays");
        assert!(scenario.reproduces(&played), "{}", scenario.name);
        let again = scenario.play().expect("it plays again");
        assert!(same_bytes(&played, &again), "replay is deterministic");
        assert!(
            played
                .incidents()
                .values()
                .any(|i| i.fingerprint == scenario.incident),
            "{} shows its incident",
            scenario.name
        );
    }
}

#[test]
fn a_log_with_a_row_taken_out_does_not_replay_to_the_same_state() {
    let mut scenario = stuck_hold();
    let at = scenario
        .rows
        .iter()
        .position(|r| r.input.contains("inject_stuck_hold"))
        .expect("the injected row is in the log");
    scenario.rows.remove(at);
    if let Ok(state) = scenario.play() {
        assert!(!scenario.reproduces(&state));
    }
}

/// Writes the files when asked to (`SAVE_SCENARIOS=1`); a plain run leaves them alone.
#[test]
fn saving_scenarios_when_asked() {
    if std::env::var("SAVE_SCENARIOS").is_err() {
        return;
    }
    for scenario in made() {
        scenario.save(&folder()).expect("saved");
    }
}

/// enforces: build plan 2.11
/// Every scenario saved under `scenarios/` plays from an empty state on this release, ends in
/// the state it was saved with, and still shows its incident.
#[test]
fn every_saved_scenario_replays_and_still_shows_its_incident() {
    let saved = Scenario::load_all(&folder()).expect("the scenarios load");
    assert!(
        saved.len() >= 2,
        "the scenarios folder holds the saved runs ({}); make them with SAVE_SCENARIOS=1",
        saved.len()
    );
    for scenario in saved {
        let state = scenario
            .play()
            .unwrap_or_else(|e| panic!("{}: {e}", scenario.name));
        assert!(
            scenario.reproduces(&state),
            "{} ends in another state now",
            scenario.name
        );
        assert!(
            state
                .incidents()
                .values()
                .any(|i| i.fingerprint == scenario.incident),
            "{} no longer shows `{}`",
            scenario.name,
            scenario.incident
        );
    }
}
