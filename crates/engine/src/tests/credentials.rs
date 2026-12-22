//! The engine makes the probes the domain says are due, through the adapters (R24), with two
//! accounts and a connection so that "only that one" is shown, and with a restart between
//! the steps.

use super::fakes::{Mode, Rig};
use super::submit::add_project;
use crate::Engine;
use crate::adapters::{SignInState, SignedIn};
use crate::config::EngineConfig;
use crate::executor::OutboxStep;
use domain::command::{Command, NewCredential, ProbeSubject};
use domain::model::credential::NeedReason;
use domain::model::effect::EffectKind;
use domain::model::infra::{IncidentKind, IncidentState};
use domain::time::Span;
use domain::types::{AccountId, CommitSha, ForgeId, ProjectId, TicketId};
use std::time::Duration;

fn account(name: &str) -> ProbeSubject {
    ProbeSubject::Account(AccountId::parse(name).unwrap())
}

fn local() -> ProbeSubject {
    ProbeSubject::Forge(ForgeId::parse("local").unwrap())
}

fn set(engine: &Engine, name: &str, subject: ProbeSubject, fingerprint: &str) {
    engine
        .submit(Command::CredentialSet(Box::new(NewCredential {
            name: name.to_string(),
            kind: "api_key".to_string(),
            subject,
            fingerprint: fingerprint.to_string(),
            expires_at: None,
            revoke_hint: "the keys page".to_string(),
        })))
        .unwrap();
}

fn refused(engine: &Engine, subject: &ProbeSubject) -> bool {
    engine.read(|s| s.is_refused(subject))
}

fn open_incidents(engine: &Engine) -> usize {
    engine.read(|s| {
        s.incidents()
            .values()
            .filter(|i| i.kind == IncidentKind::Credential && i.state == IncidentState::Open)
            .count()
    })
}

fn probes(rig: &Rig) -> Vec<String> {
    let mut calls = rig.fake.calls.lock().unwrap();
    let found = calls
        .iter()
        .filter(|c| c.starts_with("probe "))
        .cloned()
        .collect();
    calls.clear();
    found
}

#[test]
fn r24_the_engine_probes_what_is_due_and_holds_only_the_refused_account_across_restarts() {
    let rig = Rig::new("credentials");
    let engine = rig.manual();
    set(&engine, "one", account("scripted"), "c0ffee");
    set(&engine, "two", account("second"), "beef");
    drop(engine);

    let engine = rig.manual();
    engine.poll_meters();
    assert_eq!(probes(&rig), ["probe scripted", "probe second"]);
    engine.poll_meters();
    assert!(probes(&rig).is_empty(), "once a day");

    rig.fake
        .refused_accounts
        .lock()
        .unwrap()
        .push(AccountId::parse("second").unwrap());
    rig.clock.advance(Span::from_days(1));
    engine.poll_meters();
    assert_eq!(probes(&rig).len(), 2);
    assert!(refused(&engine, &account("second")));
    assert!(!refused(&engine, &account("scripted")));
    assert_eq!(open_incidents(&engine), 1);
    drop(engine);

    let engine = rig.manual();
    assert!(refused(&engine, &account("second")));
    engine.poll_meters();
    assert!(probes(&rig).is_empty(), "not again within the minute");
    rig.clock.advance(Span::from_minutes(1));
    engine.poll_meters();
    assert_eq!(probes(&rig), ["probe second"]);
    set(&engine, "two", account("second"), "f00d");
    drop(engine);

    rig.fake.refused_accounts.lock().unwrap().clear();
    let engine = rig.manual();
    assert!(refused(&engine, &account("second")), "held until it passes");
    engine.poll_meters();
    assert_eq!(probes(&rig), ["probe second"]);
    assert!(!refused(&engine, &account("second")));
    assert_eq!(open_incidents(&engine), 0);
    drop(engine);
    let engine = rig.manual();
    assert!(!refused(&engine, &account("second")));
}

#[test]
fn a_probe_that_cannot_reach_anything_releases_nothing() {
    let rig = Rig::new("unreachable");
    let engine = rig.manual();
    set(&engine, "one", account("scripted"), "c0ffee");
    *rig.fake.credential_ok.lock().unwrap() = false;
    engine.poll_meters();
    assert!(refused(&engine, &account("scripted")));
    rig.fake.set(Mode::Down);
    *rig.fake.credential_ok.lock().unwrap() = true;
    rig.clock.advance(Span::from_minutes(1));
    engine.poll_meters();
    assert!(refused(&engine, &account("scripted")));
}

fn open_change() -> EffectKind {
    EffectKind::ForgeOpenChange {
        project: ProjectId::parse("app").unwrap(),
        ticket: TicketId::parse("APP-1").unwrap(),
        branch: "work/APP-1".to_string(),
        head: CommitSha::parse(&"c".repeat(40)).unwrap(),
        title: "one".to_string(),
    }
}

#[test]
fn actions_of_a_refused_connection_wait_and_run_once_it_passes() {
    let rig = Rig::new("forge-held");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    set(&engine, "forge.local", local(), "c0ffee");
    *rig.fake.forge_refuses.lock().unwrap() = true;
    engine.poll_meters();
    assert!(refused(&engine, &local()));
    assert!(!refused(&engine, &account("scripted")));
    drop(engine);
    rig.seed_effect(open_change());

    let engine = rig.manual();
    rig.fake.calls.lock().unwrap().clear();
    assert_eq!(engine.run_outbox_once(), OutboxStep::Idle);
    assert_eq!(rig.fake.count(), 0);
    *rig.fake.forge_refuses.lock().unwrap() = false;
    rig.clock.advance(Span::from_minutes(1));
    engine.poll_meters();
    assert!(!refused(&engine, &local()));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
}

#[test]
fn a_forge_that_refuses_the_credential_in_a_call_is_held_and_the_action_is_kept() {
    let rig = Rig::new("forge-refuses");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    drop(engine);
    rig.seed_effect(open_change());

    let engine = rig.manual();
    rig.fake.set(Mode::ForgeRefusesKey);
    assert_eq!(engine.run_outbox_once(), OutboxStep::Retrying);
    assert!(refused(&engine, &local()));
    assert_eq!(open_incidents(&engine), 1);
    super::assert_plain_summaries(&engine);
    rig.fake.set(Mode::Works);
    rig.clock.advance(Span::from_minutes(1));
    engine.poll_meters();
    assert!(!refused(&engine, &local()));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
}

fn quick(rig: &Rig, wait_ms: u64) -> Engine {
    let mut config = EngineConfig::manual();
    config.call_timeout = Duration::from_millis(wait_ms);
    rig.start(config)
}

fn blocks(rig: &Rig, engine: &Engine, subject: &ProbeSubject) -> bool {
    let now = rig.clock.now_time();
    engine.read(|s| s.sign_in_blocks(subject, now))
}

#[test]
fn a_probe_that_never_returns_does_not_stop_the_new_credential_being_probed() {
    let rig = Rig::new("probe-hangs-replaced");
    let engine = quick(&rig, 100);
    set(&engine, "one", account("scripted"), "c0ffee");
    rig.fake.set(Mode::ProbeHangs);
    engine.poll_meters();
    rig.fake.stop_hanging();
    set(&engine, "one", account("scripted"), "beef");
    *rig.fake.credential_ok.lock().unwrap() = false;
    engine.poll_meters();
    assert!(refused(&engine, &account("scripted")));
    rig.fake.release();
}

#[test]
fn a_probe_that_never_returns_does_not_block_the_next_day_for_ever() {
    let rig = Rig::new("probe-hangs-next-day");
    let engine = quick(&rig, 100);
    set(&engine, "one", account("scripted"), "c0ffee");
    rig.fake.set(Mode::ProbeHangs);
    engine.poll_meters();
    assert!(!blocks(&rig, &engine, &account("scripted")));
    rig.clock.advance(Span::from_days(1));
    assert!(blocks(&rig, &engine, &account("scripted")));
    engine.poll_meters();
    assert!(!blocks(&rig, &engine, &account("scripted")));
    rig.fake.release();
}

#[test]
fn an_answer_that_comes_after_the_credential_was_replaced_changes_nothing() {
    let rig = Rig::new("probe-late");
    let engine = quick(&rig, 15_000);
    set(&engine, "one", account("scripted"), "c0ffee");
    probes(&rig);
    rig.fake.set(Mode::ProbeHangs);
    std::thread::scope(|scope| {
        let asking = scope.spawn(|| engine.poll_meters());
        while !rig
            .fake
            .calls
            .lock()
            .unwrap()
            .contains(&"probe scripted".to_string())
        {
            std::thread::sleep(Duration::from_millis(5));
        }
        set(&engine, "one", account("scripted"), "beef");
        // A second round while the first is still out asks nothing and says nothing.
        engine.poll_meters();
        assert!(blocks(&rig, &engine, &account("scripted")));
        *rig.fake.credential_ok.lock().unwrap() = false;
        rig.fake.release();
        asking.join().unwrap();
    });
    assert!(!refused(&engine, &account("scripted")));
    assert!(
        blocks(&rig, &engine, &account("scripted")),
        "the new one is not yet probed"
    );
}

#[test]
fn the_latest_version_is_not_asked_of_a_connection_not_yet_looked_at_today() {
    let rig = Rig::new("main-unprobed");
    let mut config = EngineConfig::manual();
    config.main_every = Some(Span::from_secs(1));
    let engine = rig.start(config);
    engine.submit(add_project("app", "APP")).unwrap();
    set(&engine, "forge.local", local(), "c0ffee");
    let asked = |rig: &Rig| {
        let calls = rig.fake.calls.lock().unwrap();
        calls.iter().any(|c| c == "main app")
    };
    engine.tick();
    assert!(!asked(&rig), "asked before the probe");
    engine.poll_meters();
    rig.clock.advance(Span::from_minutes(10));
    engine.tick();
    assert!(asked(&rig));
}

#[test]
fn an_action_waits_for_the_first_probe_of_the_day_of_its_connection() {
    let rig = Rig::new("forge-unprobed");
    let engine = rig.manual();
    engine.submit(add_project("app", "APP")).unwrap();
    set(&engine, "forge.local", local(), "c0ffee");
    drop(engine);
    rig.seed_effect(open_change());

    let engine = rig.manual();
    assert_eq!(engine.run_outbox_once(), OutboxStep::Idle);
    assert_eq!(rig.fake.count(), 0);
    engine.poll_meters();
    rig.clock.advance(Span::from_secs(1));
    assert_eq!(engine.run_outbox_once(), OutboxStep::Executed);
}

fn sign_in(rig: &Rig, mark: Option<(&str, i64)>) {
    *rig.fake.signed.lock().unwrap() = vec![SignInState {
        account: AccountId::parse("plan").unwrap(),
        signed_in: mark.map(|(fingerprint, days)| SignedIn {
            fingerprint: fingerprint.to_string(),
            expires_at: Some(rig.clock.now_time().plus(Span::from_days(days))),
            revoke_hint: "the account page".to_string(),
        }),
    }];
}

fn bytes_below(folder: &std::path::Path, into: &mut Vec<u8>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            bytes_below(&path, into);
        } else {
            into.extend(std::fs::read(path).unwrap());
        }
    }
}

#[test]
fn a_running_engine_records_a_sign_in_by_itself() {
    let rig = Rig::new("signin-threads");
    let engine = rig.start(EngineConfig {
        meter_every: Some(std::time::Duration::from_millis(20)),
        ..EngineConfig::manual()
    });
    sign_in(&rig, Some(("0a", 10)));
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while engine.read(|s| s.credentials().is_empty()) {
        assert!(std::time::Instant::now() < end, "it was never recorded");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn a_sign_in_is_recorded_told_near_its_end_held_when_refused_and_forgotten() {
    let rig = Rig::new("signin");
    let logins = rig.root.join("logins").join("plan");
    std::fs::create_dir_all(&logins).unwrap();
    std::fs::write(logins.join(".credentials.json"), "canary-login-file").unwrap();
    let plan = account("plan");

    let engine = rig.manual();
    sign_in(&rig, Some(("0a", 10)));
    engine.poll_meters();
    assert_eq!(probes(&rig), ["probe plan"]);
    let needs = engine.read(|s| s.credential_needs(rig.clock.now_time()));
    assert!(matches!(needs[0].why, NeedReason::Ends { .. }), "{needs:?}");
    engine.poll_meters();
    assert!(probes(&rig).is_empty(), "the same sign-in is not set again");

    rig.fake
        .refused_accounts
        .lock()
        .unwrap()
        .push(AccountId::parse("plan").unwrap());
    rig.clock.advance(Span::from_days(1));
    engine.poll_meters();
    assert!(refused(&engine, &plan));
    drop(engine);

    // Signing in again, after a restart, lifts the hold once the new one passes.
    let engine = rig.manual();
    rig.fake.refused_accounts.lock().unwrap().clear();
    sign_in(&rig, Some(("0b", 100)));
    engine.poll_meters();
    assert!(!refused(&engine, &plan));
    assert_eq!(open_incidents(&engine), 0);
    engine
        .read_store(|s| s.backup("manual", rig.clock.now_time()))
        .unwrap();

    sign_in(&rig, None);
    engine.poll_meters();
    assert!(engine.read(|s| s.credentials().is_empty()));
    drop(engine);

    let mut kept = Vec::new();
    for entry in std::fs::read_dir(&rig.root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() && !path.ends_with("logins") {
            bytes_below(&path, &mut kept);
        }
    }
    let kept = String::from_utf8_lossy(&kept);
    assert!(kept.contains("the account page"), "the records were read");
    assert!(!kept.contains("canary-login-file"));
}
