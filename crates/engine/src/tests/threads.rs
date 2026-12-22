//! The threads: executors that run effects without being driven, a ticker, and a stop that
//! joins them, even with a call in flight.

use super::fakes::{Mode, Rig, stop_service};
use crate::config::EngineConfig;
use crate::error::EngineError;
use domain::command::Command;
use domain::model::effect::EffectState;
use domain::time::Span;
use std::time::{Duration, Instant};

fn threaded() -> EngineConfig {
    EngineConfig {
        executors: 2,
        call_timeout: Duration::from_millis(80),
        idle_wait: Duration::from_millis(5),
        max_in_flight: 16,
        tick_every: Some(Duration::from_millis(10)),
        meter_every: None,
        main_every: None,
        housekeeping: None,
    }
}

fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < limit, "gave up waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_executor_threads_run_an_effect_and_the_ticker_ticks() {
    let rig = Rig::new("threads");
    let id = rig.seed_effect(stop_service("web"));
    let engine = rig.start(threaded());
    wait_until("the effect to be applied", || {
        engine.read(|s| {
            s.effect(&id)
                .is_some_and(|e| e.state == EffectState::Applied)
        })
    });
    wait_until("two ticks", || engine.read(|s| s.tick_number()) >= 2);
    assert_eq!(rig.fake.count(), 1);
    engine.stop();
}

#[test]
fn a_hung_call_on_a_thread_is_timed_out_retried_and_goes_through() {
    let rig = Rig::new("threads-hang");
    let id = rig.seed_effect(stop_service("web"));
    rig.fake.set(Mode::Hangs);
    let engine = rig.start(threaded());
    wait_until("the first call", || rig.fake.count() >= 1);
    // The call is given up and the effect is waiting for its next try, not claimed.
    wait_until("the effect to be released", || {
        engine
            .outbox_counts()
            .is_ok_and(|c| c.pending == 1 && c.claimed == 0)
    });
    rig.fake.set(Mode::Works);
    rig.clock.advance(Span::from_secs(31));
    wait_until("the retry to be applied", || {
        // An effect that finds the hung call's thread not yet back is put back for a moment.
        rig.clock.advance(Span::from_millis(10));
        engine.read(|s| {
            s.effect(&id)
                .is_some_and(|e| e.state == EffectState::Applied)
        })
    });
    assert!(rig.fake.count() >= 2);
    engine.stop();
}

/// A runtime that does not answer keeps the meters waiting, not the one executor that there is.
#[test]
fn a_runtime_that_hangs_does_not_keep_the_executor_from_carrying_out_effects() {
    let rig = Rig::new("meters-hang");
    let id = rig.seed_effect(stop_service("web"));
    rig.fake.set(Mode::MetersHang);
    let config = EngineConfig {
        executors: 1,
        call_timeout: Duration::from_millis(1_500),
        meter_every: Some(Duration::from_millis(10)),
        tick_every: None,
        ..threaded()
    };
    let engine = rig.start(config);
    let started = Instant::now();
    wait_until("the effect to be applied", || {
        engine.read(|s| {
            s.effect(&id)
                .is_some_and(|e| e.state == EffectState::Applied)
        })
    });
    // Reading the meter waits one and a half seconds for an answer; the effect did not wait.
    assert!(
        started.elapsed() < Duration::from_millis(1_000),
        "{:?}",
        started.elapsed()
    );
    engine.stop();
}

/// enforces: stop-joins
#[test]
fn stop_joins_its_threads_even_with_a_call_in_flight() {
    let rig = Rig::new("stop");
    rig.seed_effect(stop_service("web"));
    rig.fake.set(Mode::Hangs);
    let config = EngineConfig {
        call_timeout: Duration::from_secs(30),
        ..threaded()
    };
    let engine = rig.start(config);
    wait_until("the call to start", || rig.fake.count() >= 1);
    let started = Instant::now();
    engine.stop();
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    assert!(engine.is_stopped());
    // Nothing is accepted after the stop.
    assert!(matches!(
        engine.submit(Command::Pause),
        Err(EngineError::Stopped)
    ));
    assert!(engine.tick().phases.is_empty());
    // Stopping again is harmless.
    engine.stop();
    rig.fake.release();
    // The abandoned effect is still claimed or pending, and runs at the next start.
    drop(engine);
    rig.fake.set(Mode::Works);
    let again = rig.manual();
    assert_eq!(again.run_outbox_once(), crate::OutboxStep::Executed);
}
