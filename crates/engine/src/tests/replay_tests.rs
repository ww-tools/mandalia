//! Replay: the recorded inputs, applied again to an empty state, give the state the engine
//! has, byte for byte; and a log that does not fit is refused.

use super::fakes::Rig;
use super::submit::{add_project, new_change};
use crate::core::FailMode;
use crate::phases::Phase;
use crate::record::{ReplayError, replay, replay_and_compare, same_bytes};
use domain::command::Command;
use domain::policy::Policy;
use domain::state::State;
use domain::time::Span;

fn busy_engine(rig: &Rig) -> crate::Engine {
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    engine.submit(new_change("app", "one")).unwrap();
    engine.submit(new_change("app", "two")).unwrap();
    engine.tick();
    rig.clock.advance(Span::from_secs(5));
    // A refused command and a failing phase are in the log too.
    engine.submit(Command::Resume).unwrap();
    engine.fail_phase(Some((Phase::Advance, FailMode::Panic)));
    engine.tick();
    engine.fail_phase(None);
    rig.clock.advance(Span::from_secs(5));
    engine.tick();
    engine
}

/// enforces: B25
#[test]
fn b25_replay_of_a_recorded_log_reproduces_the_state_byte_for_byte() {
    let rig = Rig::new("replay");
    let engine = busy_engine(&rig);
    let live = engine.read(Clone::clone);
    let rows = engine.recent_inputs();
    assert!(rows.len() > 10, "{}", rows.len());
    let start = State::new(Policy::default());
    let got = replay(start.clone(), &rows).unwrap();
    assert!(same_bytes(&got, &live));
    let result = replay_and_compare(start, &rows, &live).unwrap();
    assert!(result.identical, "{:?}", result.differences);
    // It is also what the disk holds.
    let loaded = engine.read_store(|s| s.load().unwrap());
    assert!(same_bytes(&got, &loaded));
}

#[test]
fn a_log_with_a_row_missing_does_not_reproduce_the_state() {
    let rig = Rig::new("replay-gap");
    let engine = busy_engine(&rig);
    let live = engine.read(Clone::clone);
    let mut rows = engine.recent_inputs();
    // Take out a row that changed something: the first ticket.
    let at = rows
        .iter()
        .position(|r| r.input.contains("create_ticket"))
        .unwrap();
    rows.remove(at);
    let start = State::new(Policy::default());
    match replay_and_compare(start, &rows, &live) {
        Ok(c) => {
            assert!(!c.identical);
            assert!(!c.differences.is_empty());
        }
        Err(ReplayError::Diverged { .. }) => {}
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn a_log_that_does_not_belong_to_its_starting_point_is_refused_in_plain_words() {
    let rig = Rig::new("replay-wrong-start");
    let engine = busy_engine(&rig);
    let rows = engine.recent_inputs();
    // Start from a state that already ran some ticks: the tick counts cannot agree.
    let mut later = State::new(Policy::default());
    domain::apply::apply(
        &mut later,
        Command::Tick,
        domain::time::Time::from_millis(1),
    );
    let err = replay(later, &rows).unwrap_err();
    assert!(matches!(err, ReplayError::Diverged { .. }), "{err:?}");
    assert!(err.plain().contains("do not fit"));
}

#[test]
fn a_row_nobody_can_read_is_named() {
    let rows = vec![store::ReplayRow {
        tick: 0,
        at: domain::time::Time::EPOCH,
        input: "{\"nonsense\": 1}".to_string(),
    }];
    let err = replay(State::new(Policy::default()), &rows).unwrap_err();
    assert!(
        matches!(err, ReplayError::Unreadable { row: 0, .. }),
        "{err:?}"
    );
}
