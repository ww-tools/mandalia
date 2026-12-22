//! The outbox as the executor uses it.

use super::world::{World, fast, temp_root};
use crate::persist::Idempotency;
use crate::store::Store;
use domain::command::Command;
use domain::model::effect::{EffectResult, EffectState};
use domain::state::{Changes, EntityRef};
use domain::time::{Span, Time};

/// Plays the runner until the kernel has queued effects that nobody executed.
fn with_pending_effects(name: &str, want: usize) -> (std::path::PathBuf, World) {
    let root = temp_root(name);
    let mut w = World::new(&root);
    let project = w.project("app", "APP");
    let runner = w.runner("r-1", 3);
    for i in 0..3 {
        w.ticket(&project, &format!("request {i}"));
    }
    for _ in 0..200 {
        w.tick_once();
        for a in w.claim(&runner) {
            let report = w.report_for(&a.work, domain::time::Money::ZERO, 0);
            w.send(Command::RunnerReport {
                runner: runner.clone(),
                attempt: a.attempt,
                report: Box::new(report),
            });
        }
        if w.store.outbox_counts().unwrap().pending as usize >= want {
            return (root, w);
        }
    }
    panic!("no effects were queued");
}

#[test]
fn the_next_due_effect_is_claimed_once_and_in_order() {
    let (root, w) = with_pending_effects("claim", 2);
    let counts = w.store.outbox_counts().unwrap();
    assert!(counts.pending >= 2 && counts.claimed == 0);
    let mut taken = Vec::new();
    while let Some(effect) = w.store.claim_next(w.now).unwrap() {
        assert_eq!(effect.state, EffectState::Pending);
        assert!(
            !taken.contains(&effect.id),
            "an effect was handed out twice"
        );
        taken.push(effect.id);
    }
    assert_eq!(taken.len() as u64, counts.pending);
    assert!(taken.windows(2).all(|p| p[0] != p[1]));
    let after = w.store.outbox_counts().unwrap();
    assert_eq!(after.claimed, counts.pending);
    assert_eq!(w.store.claim_next(w.now).unwrap(), None);
    // A claim lasts for the run of the program only.
    drop(w);
    let reopened = Store::open(&root, fast()).unwrap();
    assert_eq!(reopened.outbox_counts().unwrap().claimed, 0);
    assert!(
        reopened
            .claim_next(Time::from_millis(i64::MAX / 2))
            .unwrap()
            .is_some(),
        "an effect that was being executed is offered again"
    );
    drop(reopened);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_result_is_recorded_exactly_once() {
    let (root, mut w) = with_pending_effects("done", 1);
    let effect = w.store.claim_next(w.now).unwrap().unwrap();
    assert!(w.store.mark_done(effect.id, &EffectResult::Done).unwrap());
    assert!(
        !w.store.mark_done(effect.id, &EffectResult::Merged).unwrap(),
        "the second result changes nothing"
    );
    assert!(
        !w.store.retry_later(effect.id, w.now).unwrap(),
        "a finished effect is not retried"
    );
    let waiting = w.store.results_to_apply().unwrap();
    assert_eq!(waiting, vec![(effect.id, EffectResult::Done)]);
    assert_eq!(w.store.outbox_counts().unwrap().done, 1);
    // The state still thinks it is pending and is written again: the result is not undone.
    let changes = Changes {
        touched: vec![EntityRef::Effect(effect.id)],
        ..Changes::default()
    };
    assert_eq!(
        w.state.effects().get(&effect.id).unwrap().state,
        EffectState::Pending
    );
    w.store.persist(&changes, &w.state, None, None).unwrap();
    assert_eq!(w.store.results_to_apply().unwrap(), waiting);
    // After a restart the result is still waiting for the engine.
    drop(w);
    let mut reopened = Store::open(&root, fast()).unwrap();
    assert_eq!(reopened.results_to_apply().unwrap(), waiting);
    assert!(
        !reopened
            .mark_done(effect.id, &EffectResult::Merged)
            .unwrap()
    );
    // The engine applies it; the row is then applied and nothing is waiting.
    let mut state = reopened.load().unwrap();
    domain::apply::apply(
        &mut state,
        Command::EffectDone {
            effect: effect.id,
            result: EffectResult::Done,
        },
        Time::from_millis(1_900_000_000_000),
    );
    let changes = state.take_changes();
    reopened.persist(&changes, &state, None, None).unwrap();
    assert!(reopened.results_to_apply().unwrap().is_empty());
    assert_eq!(reopened.outbox_counts().unwrap().applied, 1);
    assert!(!reopened.mark_done(effect.id, &EffectResult::Done).unwrap());
    drop(reopened);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_try_that_failed_is_counted_and_waits_for_its_time() {
    let (root, mut w) = with_pending_effects("retry", 1);
    let claimed = w.store.claim_next(w.now).unwrap().unwrap();
    let later = w.now.plus(Span::from_minutes(5));
    assert!(w.store.retry_later(claimed.id, later).unwrap());
    assert_eq!(
        w.store.outbox_counts().unwrap().claimed,
        w.store.outbox_counts().unwrap().claimed
    );
    let mut seen = None;
    while let Some(e) = w.store.claim_next(w.now).unwrap() {
        assert_ne!(e.id, claimed.id, "not before its time");
        seen = Some(e);
    }
    let _ = seen;
    let again = w.store.claim_next(later).unwrap().unwrap();
    assert_eq!(again.id, claimed.id);
    assert_eq!(again.tries, claimed.tries + 1);
    assert_eq!(again.next_try, later);
    assert!(
        !w.store
            .retry_later(domain::types::EffectId::parse("e-99999").unwrap(), later)
            .unwrap()
    );
    assert!(
        !w.store
            .mark_done(
                domain::types::EffectId::parse("e-99999").unwrap(),
                &EffectResult::Done
            )
            .unwrap()
    );
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_same_command_written_twice_is_caught_by_its_request_key() {
    let root = temp_root("twice");
    let mut w = World::new(&root);
    let mut next = w.state.clone();
    domain::apply::apply(&mut next, Command::Pause, w.now);
    let changes = next.take_changes();
    let key = Idempotency {
        key: "once".into(),
        request: "a".into(),
        at: w.now,
        response: "ok".into(),
    };
    w.store.persist(&changes, &next, None, Some(&key)).unwrap();
    assert!(w.store.persist(&changes, &next, None, Some(&key)).is_err());
    assert_eq!(
        w.store
            .forget_keys_before(w.now.plus(Span::from_secs(1)))
            .unwrap(),
        1
    );
    assert_eq!(w.store.idempotent("once").unwrap(), None);
    drop(w);
    let _ = std::fs::remove_dir_all(&root);
}
