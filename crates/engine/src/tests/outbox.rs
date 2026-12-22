//! The outbox executor: an effect runs at least once and its result is applied exactly once,
//! whatever stops the program on the way (invariant 7); a call that hangs or fails is tried
//! again later with the backoff of the domain.

use super::fakes::{Mode, Rig, stop_service};
use super::incident_fingerprints;
use super::submit::add_project;
use crate::config::EngineConfig;
use crate::executor::{CrashPoint, OutboxStep};
use domain::command::{Command, ProbeSubject, RefusalCode, Reply};
use domain::model::effect::{EffectKind, EffectResult, EffectState, StatusState};
use domain::time::Span;
use domain::types::{CommitSha, EffectId, ForgeId, ProjectId};
use std::time::Duration;
use store::EventQuery;

fn effect_state(engine: &crate::Engine, id: EffectId) -> EffectState {
    engine.read(|s| s.effect(&id).unwrap().state.clone())
}

fn applied_events(engine: &crate::Engine) -> usize {
    engine.read_store(|s| {
        let query = EventQuery {
            kinds: vec!["effect.applied".to_string()],
            ..EventQuery::default()
        };
        s.events(&query, None, 1000).unwrap().items.len()
    })
}

fn short_calls() -> EngineConfig {
    EngineConfig {
        call_timeout: Duration::from_millis(60),
        ..EngineConfig::manual()
    }
}

#[test]
fn an_effect_runs_and_its_result_is_applied() {
    let rig = Rig::new("runs");
    let id = rig.seed_effect(stop_service("web"));
    let engine = rig.manual();
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    assert_eq!(effect_state(&engine, id), EffectState::Applied);
    assert_eq!(rig.fake.count(), 1);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Idle);
    assert_eq!(applied_events(&engine), 1);
}

/// enforces: inv7
#[test]
fn inv7_an_effect_executed_twice_applies_once() {
    let rig = Rig::new("twice");
    let id = rig.seed_effect(stop_service("web"));
    let engine = rig.manual();
    // The adapter answers and the program dies before anything is recorded.
    engine.crash_at(Some(CrashPoint::Called));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Crashed);
    assert!(engine.is_stopped());
    assert_eq!(rig.fake.count(), 1);
    drop(engine);
    // The next start runs it again, and applies the result once.
    let engine = rig.manual();
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    assert_eq!(rig.fake.count(), 2, "executed twice");
    assert_eq!(effect_state(&engine, id), EffectState::Applied);
    assert_eq!(applied_events(&engine), 1, "applied once");
    // A second result for the same effect is refused and changes nothing.
    let again = engine
        .submit(Command::EffectDone {
            effect: id,
            result: EffectResult::Done,
        })
        .unwrap();
    let Reply::Refused(refusal) = again else {
        panic!("not refused: {again:?}")
    };
    assert_eq!(refusal.code, RefusalCode::WrongState);
    assert_eq!(applied_events(&engine), 1);
}

/// enforces: inv7 inv8
#[test]
fn inv8_a_crash_at_every_point_of_an_effect_converges_to_the_same_end() {
    let end = |point: Option<CrashPoint>| {
        let rig = Rig::new("every-point");
        let id = rig.seed_effect(stop_service("web"));
        let engine = rig.manual();
        if let Some(point) = point {
            engine.crash_at(Some(point));
            assert_eq!(engine.run_outbox_once(), OutboxStep::Crashed, "{point:?}");
            drop(engine);
        } else {
            drop(engine);
        }
        let engine = rig.manual();
        // The recorded result, if any, is applied at start; otherwise the effect runs again.
        while engine.run_outbox_once() == OutboxStep::Executed {}
        assert_eq!(effect_state(&engine, id), EffectState::Applied, "{point:?}");
        (
            engine.outbox_counts().unwrap(),
            applied_events(&engine),
            rig.fake.count(),
        )
    };
    let clean = end(None);
    for point in [
        CrashPoint::Claimed,
        CrashPoint::Called,
        CrashPoint::Recorded,
    ] {
        let (counts, applied, calls) = end(Some(point));
        assert_eq!((counts, applied), (clean.0, clean.1), "{point:?}");
        // Only a crash after the call and before the record makes it run twice; a result that
        // was recorded is applied without running the effect again.
        let expected_calls = if point == CrashPoint::Called { 2 } else { 1 };
        assert_eq!(calls, expected_calls, "{point:?}");
    }
}

#[test]
fn a_result_recorded_before_a_stop_is_applied_at_start_without_running_again() {
    let rig = Rig::new("recorded");
    let id = rig.seed_effect(stop_service("web"));
    let engine = rig.manual();
    engine.crash_at(Some(CrashPoint::Recorded));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Crashed);
    drop(engine);
    let engine = rig.manual();
    assert_eq!(effect_state(&engine, id), EffectState::Applied);
    assert_eq!(rig.fake.count(), 1);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Idle);
}

#[test]
fn an_adapter_that_hangs_is_timed_out_and_the_effect_is_retried_later() {
    let rig = Rig::new("hangs");
    let id = rig.seed_effect(stop_service("web"));
    let engine = rig.start(short_calls());
    rig.fake.set(Mode::Hangs);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Retrying);
    let counts = engine.outbox_counts().unwrap();
    assert_eq!((counts.pending, counts.claimed, counts.applied), (1, 0, 0));
    // Not before the backoff has passed: 30 seconds for the first miss.
    rig.clock.advance(Span::from_secs(29));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Idle);
    rig.fake.set(Mode::Works);
    engine.wait_for_calls();
    rig.clock.advance(Span::from_secs(2));
    // The call that hung was let go just now and holds the effect until its thread is back; a
    // step that comes too early puts the effect off again, by the records' clock.
    let mut step = engine.run_outbox_once();
    for _ in 0..500 {
        if step != OutboxStep::Idle {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
        rig.clock.advance(Span::from_secs(60));
        step = engine.run_outbox_once();
    }
    assert_eq!(step, OutboxStep::Executed);
    assert_eq!(effect_state(&engine, id), EffectState::Applied);
    assert_eq!(rig.fake.count(), 2);
}

#[test]
fn an_unreachable_forge_backs_off_and_after_six_tries_is_one_incident() {
    let rig = Rig::new("down");
    // Give the forge a project to be about.
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    drop(engine);
    let id = rig.seed_effect(EffectKind::ForgePostStatus {
        project: ProjectId::parse("app").unwrap(),
        commit: CommitSha::parse(&"a".repeat(40)).unwrap(),
        name: "check".to_string(),
        state: StatusState::Success,
        text: "ok".to_string(),
    });
    let engine = rig.manual();
    rig.fake.set(Mode::Down);
    let mut times = Vec::new();
    while times.len() < 6 {
        match engine.run_outbox_once() {
            OutboxStep::Retrying => times.push(rig.clock.now_time()),
            OutboxStep::Idle => rig.clock.advance(Span::from_secs(10)),
            OutboxStep::Executed | OutboxStep::Crashed => panic!("the call should have failed"),
        }
        assert!(
            rig.clock
                .now_time()
                .since(times.first().copied().unwrap_or(rig.clock.now_time()))
                .secs()
                < 7_200
        );
    }
    let waits: Vec<i64> = times.windows(2).map(|w| w[1].since(w[0]).secs()).collect();
    // The waits grow: 30 s doubling.
    assert!(waits.windows(2).all(|w| w[1] >= w[0]), "{waits:?}");
    assert!(waits[0] >= 30 && waits[0] < 50, "{waits:?}");
    assert!(waits[4] >= 480, "{waits:?}");
    let incidents: Vec<String> = engine.read(|s| {
        s.incidents()
            .values()
            .map(|i| i.fingerprint.clone())
            .collect()
    });
    assert_eq!(incidents, vec!["outage:local".to_string()]);
    // When the forge returns the effect goes through; the incident stays for a person.
    rig.fake.set(Mode::Works);
    rig.clock.advance(Span::from_minutes(31));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    assert_eq!(effect_state(&engine, id), EffectState::Applied);
}

#[test]
fn a_forge_that_says_no_gives_a_failed_result_that_is_applied() {
    let rig = Rig::new("says-no");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    drop(engine);
    let id = rig.seed_effect(EffectKind::ForgeCloseChange {
        project: ProjectId::parse("app").unwrap(),
        ticket: domain::types::TicketId::parse("APP-1").unwrap(),
        why: "cancelled".to_string(),
    });
    let engine = rig.manual();
    rig.fake.set(Mode::SaysNo);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    assert_eq!(effect_state(&engine, id), EffectState::Applied);
    assert_eq!(rig.fake.count(), 1);
}

#[test]
fn an_effect_for_a_project_with_no_forge_is_failed_not_stuck() {
    let rig = Rig::new("no-forge");
    let id = rig.seed_effect(EffectKind::ForgeCloseChange {
        project: ProjectId::parse("ghost").unwrap(),
        ticket: domain::types::TicketId::parse("GHO-1").unwrap(),
        why: "cancelled".to_string(),
    });
    let engine = rig.manual();
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    assert_eq!(effect_state(&engine, id), EffectState::Applied);
    assert_eq!(rig.fake.count(), 0);
}

#[test]
fn the_tick_applies_a_result_that_was_recorded_but_could_not_be_applied() {
    let rig = Rig::new("tick-applies");
    let id = rig.seed_effect(stop_service("web"));
    let engine = rig.manual();
    // The result is recorded, and then saving the applied state fails.
    engine.fail_save_at(Some(0));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    let counts = engine.outbox_counts().unwrap();
    assert_eq!((counts.done, counts.applied), (1, 0));
    // The state shows what the records hold: the result is there, not yet applied.
    assert_eq!(
        effect_state(&engine, id),
        EffectState::Done(EffectResult::Done)
    );
    assert_eq!(applied_events(&engine), 0);
    // The disk works again; the next tick applies what was recorded, and runs nothing again.
    engine.fail_save_at(None);
    assert!(engine.tick().failed().is_empty());
    assert_eq!(effect_state(&engine, id), EffectState::Applied);
    assert_eq!(applied_events(&engine), 1);
    assert_eq!(rig.fake.count(), 1);
}

/// enforces: R9
#[test]
fn r09_two_actions_stuck_behind_one_down_forge_are_one_incident() {
    let rig = Rig::new("outage-one");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    drop(engine);
    for name in ["one", "two", "three"] {
        rig.seed_effect(EffectKind::ForgePostStatus {
            project: ProjectId::parse("app").unwrap(),
            commit: CommitSha::parse(&"a".repeat(40)).unwrap(),
            name: name.to_string(),
            state: StatusState::Success,
            text: "ok".to_string(),
        });
    }
    let engine = rig.manual();
    rig.fake.set(Mode::Down);
    let mut retries = 0;
    for _ in 0..4_000 {
        match engine.run_outbox_once() {
            OutboxStep::Retrying => retries += 1,
            OutboxStep::Idle => rig.clock.advance(Span::from_secs(10)),
            OutboxStep::Executed | OutboxStep::Crashed => panic!("the call should have failed"),
        }
        if retries >= 24 {
            break;
        }
    }
    assert!(retries >= 24, "{retries}");
    let incidents: Vec<(String, u32)> = engine.read(|s| {
        s.incidents()
            .values()
            .map(|i| (i.fingerprint.clone(), i.count))
            .collect()
    });
    assert_eq!(incidents.len(), 1, "{incidents:?}");
    assert_eq!(incidents[0].0, "outage:local");
    assert!(incidents[0].1 >= 2, "later tries are sightings of it");
    super::assert_plain_summaries(&engine);
}

fn close_effect() -> EffectKind {
    EffectKind::ForgeCloseChange {
        project: ProjectId::parse("app").unwrap(),
        ticket: domain::types::TicketId::parse("APP-1").unwrap(),
        why: "the ticket was cancelled".to_string(),
    }
}

/// The domain counts a refused close as done, so a change request may stay open: that must
/// not be silent, whether the answer is applied at once or only after a restart.
#[test]
fn a_forge_that_refuses_to_close_a_change_request_is_an_incident() {
    let rig = Rig::new("close-refused");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    drop(engine);
    let id = rig.seed_effect(close_effect());
    let engine = rig.manual();
    rig.fake.set(Mode::SaysNo);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    assert_eq!(effect_state(&engine, id), EffectState::Applied);
    assert_eq!(incident_fingerprints(&engine), vec!["close-refused:APP-1"]);
    super::assert_plain_summaries(&engine);
}

#[test]
fn a_refused_close_that_is_applied_after_a_restart_is_an_incident_too() {
    let rig = Rig::new("close-refused-restart");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    drop(engine);
    let id = rig.seed_effect(close_effect());
    let engine = rig.manual();
    rig.fake.set(Mode::SaysNo);
    engine.crash_at(Some(CrashPoint::Recorded));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Crashed);
    drop(engine);
    // The result was recorded and not applied; the next start applies it.
    let engine = rig.manual();
    assert_eq!(effect_state(&engine, id), EffectState::Applied);
    assert_eq!(incident_fingerprints(&engine), vec!["close-refused:APP-1"]);
}

#[test]
fn a_refused_credential_holds_that_connection_only_until_a_probe_passes() {
    let rig = Rig::new("refused-key");
    let status = rig.seed_effect(EffectKind::ForgePostStatus {
        project: ProjectId::parse("app").unwrap(),
        commit: CommitSha::parse(&"a".repeat(40)).unwrap(),
        name: "merge".to_string(),
        state: StatusState::Success,
        text: "done".to_string(),
    });
    let service = rig.seed_effect(stop_service("web"));
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    let forge = ForgeId::parse("local").unwrap();
    let held = |e: &crate::Engine| e.read(|s| s.is_refused(&ProbeSubject::Forge(forge.clone())));
    *rig.fake.credential_ok.lock().unwrap() = false;
    rig.fake.set(Mode::ForgeRefusesKey);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Retrying);
    assert!(held(&engine));
    // Everything that is not this connection goes on.
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    assert_eq!(effect_state(&engine, service), EffectState::Applied);
    // While held the action is not tried, and nothing is counted against it.
    rig.fake.calls.lock().unwrap().clear();
    rig.clock.advance(Span::from_hours(1));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Idle);
    assert_eq!(rig.fake.count(), 0);
    assert_eq!(effect_state(&engine, status), EffectState::Pending);
    assert_eq!(engine.read(|s| s.incidents().len()), 1);
    // A probe that does not pass leaves it held; one that passes lets the action go.
    engine.poll_meters();
    assert!(held(&engine));
    *rig.fake.credential_ok.lock().unwrap() = true;
    rig.fake.set(Mode::Works);
    rig.clock.advance(Span::from_minutes(1));
    engine.poll_meters();
    assert!(!held(&engine));
    rig.clock.advance(Span::from_hours(1));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    assert_eq!(effect_state(&engine, status), EffectState::Applied);
}

#[test]
fn a_refused_question_about_main_holds_the_connection_too() {
    let rig = Rig::new("refused-main");
    let engine = rig.start(EngineConfig {
        main_every: Some(Span::from_secs(30)),
        ..EngineConfig::manual()
    });
    engine.submit(add_project("app", "APP")).unwrap();
    rig.fake.set(Mode::ForgeRefusesKey);
    let forge = ForgeId::parse("local").unwrap();
    engine.tick();
    assert!(engine.read(|s| s.is_refused(&ProbeSubject::Forge(forge.clone()))));
    // While held, main is not asked about again.
    rig.fake.calls.lock().unwrap().clear();
    rig.clock.advance(Span::from_hours(1));
    engine.tick();
    assert_eq!(rig.fake.count(), 0);
}

fn install() -> [Command; 2] {
    [
        Command::AcceptTerms {
            option: "acme.program".to_string(),
            digest: "c0ffee".to_string(),
        },
        Command::InstallProgram {
            name: "acme".to_string(),
            version: "1.0.0".to_string(),
            terms: "c0ffee".to_string(),
        },
    ]
}

/// Waits for the install thread to record and apply what came of it.
fn install_ended(engine: &crate::Engine) {
    for _ in 0..500 {
        if !engine.read(|s| s.program_installing("acme")) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    unreachable!("the install did not end");
}

#[test]
fn an_install_is_refused_until_the_terms_are_accepted() {
    let rig = Rig::new("install-terms");
    let engine = rig.manual();
    let [accept, ask] = install();
    let Reply::Refused(refusal) = engine.submit(ask.clone()).unwrap() else {
        unreachable!("not refused");
    };
    assert!(refusal.message.contains("agree to them"), "{refusal:?}");
    engine.submit(accept).unwrap();
    engine.submit(ask.clone()).unwrap();
    // Asked twice, it is installed once.
    engine.submit(ask).unwrap();
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    install_ended(&engine);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Idle);
    assert_eq!(rig.fake.count(), 1);
    assert_eq!(
        engine.read(|s| s.program_failure("acme").map(String::from)),
        None
    );
}

#[test]
fn an_install_shows_its_progress_leaves_other_actions_going_and_a_restart_starts_it_again() {
    let rig = Rig::new("install-restart");
    let engine = rig.manual();
    for command in install() {
        engine.submit(command).unwrap();
    }
    rig.fake.set(Mode::Hangs);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    while rig.fake.count() == 0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(engine.program_progress("acme"), Some(7));
    // The claim is held: it is not started a second time beside itself.
    assert_eq!(engine.run_outbox_once(), OutboxStep::Idle);
    // Stopping cancels the download and records nothing.
    drop(engine);
    rig.fake.stop_hanging();
    let engine = rig.manual();
    assert!(engine.read(|s| s.program_installing("acme")));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
    install_ended(&engine);
    assert_eq!(rig.fake.count(), 2);
    assert_eq!(engine.program_progress("acme"), None);
}

#[test]
fn a_failed_install_keeps_its_reason_until_it_is_asked_for_again() {
    let rig = Rig::new("install-fails");
    let engine = rig.manual();
    let [accept, ask] = install();
    engine.submit(accept).unwrap();
    engine.submit(ask.clone()).unwrap();
    rig.fake.set(Mode::SaysNo);
    engine.run_outbox_once();
    install_ended(&engine);
    let why = engine.read(|s| s.program_failure("acme").map(String::from));
    assert_eq!(why.as_deref(), Some("no"));
    rig.fake.set(Mode::Works);
    engine.submit(ask).unwrap();
    assert_eq!(
        engine.read(|s| s.program_failure("acme").map(String::from)),
        None
    );
}

#[test]
fn a_new_pin_is_asked_for_while_an_older_install_still_waits() {
    let rig = Rig::new("install-new-pin");
    let engine = rig.manual();
    let [accept, older] = install();
    engine.submit(accept).unwrap();
    engine.submit(older).unwrap();
    // An upgrade came before the older one was carried out.
    let newer = Command::InstallProgram {
        name: "acme".to_string(),
        version: "1.1.0".to_string(),
        terms: "c0ffee".to_string(),
    };
    engine.submit(newer).unwrap();
    assert_eq!(engine.outbox_counts().unwrap().pending, 2);
}
