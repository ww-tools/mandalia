//! Sign-ins from end to end in the domain (R24, spec 10 section 5), with two accounts and two
//! connections so that "only that one" is shown.

use crate::apply::apply;
use crate::command::{
    AgentEnd, Command, NewCredential, ProbeOutcome, ProbeSubject, RefusalCode, Reply,
};
use crate::model::credential::NeedReason;
use crate::model::event::{Actor, EventKind};
use crate::model::infra::{IncidentKind, IncidentState};
use crate::policy::Policy;
use crate::sim::{World, ended};
use crate::state::{Entity, HoldReason, State};
use crate::time::Span;
use crate::types::{AccountId, ForgeId, RunnerId};

fn account(name: &str) -> ProbeSubject {
    ProbeSubject::Account(AccountId::parse(name).unwrap())
}

fn local() -> ProbeSubject {
    ProbeSubject::Forge(ForgeId::parse("local").unwrap())
}

/// Small requests run on `second`, everything else on `scripted`.
fn two_accounts() -> (World, RunnerId) {
    let mut policy = Policy::default();
    policy.profiles.small.account = AccountId::parse("second").unwrap();
    let mut w = World::with_policy(policy);
    let r = w.runner("r1", 8);
    (w, r)
}

fn open_incidents(w: &World) -> Vec<String> {
    w.state
        .incidents()
        .values()
        .filter(|i| i.kind == IncidentKind::Credential && i.state == IncidentState::Open)
        .map(|i| i.fingerprint.clone())
        .collect()
}

fn due(w: &World) -> Vec<ProbeSubject> {
    w.state
        .probes_due(w.now)
        .into_iter()
        .map(|p| p.subject)
        .collect()
}

#[test]
fn a_credential_is_probed_when_set_then_once_a_day_and_never_holds_its_value() {
    let (mut w, _) = two_accounts();
    assert_eq!(w.credential(account("scripted"), "c0ffee"), Reply::Done);
    assert_eq!(due(&w), [account("scripted")]);
    assert!(w.state.sign_in_blocks(&account("scripted"), w.now));
    w.probe(account("scripted"), ProbeOutcome::Passed);
    assert!(due(&w).is_empty());
    assert!(!w.state.sign_in_blocks(&account("scripted"), w.now));
    let name = "runtime.scripted.api_key".to_string();
    assert_eq!(w.state.credential(&name).unwrap().last_passed, Some(w.now));
    w.pass(Span::from_days(1));
    assert_eq!(due(&w), [account("scripted")]);
    assert!(w.state.sign_in_blocks(&account("scripted"), w.now));
    // A value in the place of the fingerprint is refused: by its letters, or by its length.
    let long_hex = "c0ffee00".repeat(5);
    for value in ["sk-canary", long_hex.as_str()] {
        let Reply::Refused(refusal) = w.credential(account("scripted"), value) else {
            panic!("accepted a value");
        };
        assert_eq!(refusal.code, RefusalCode::InvalidRequest);
    }
}

#[test]
fn a_step_waits_for_the_first_probe_of_the_day_of_the_sign_in_it_uses() {
    let (mut w, r) = two_accounts();
    let p = w.gated_project("app", "APP");
    w.credential(account("scripted"), "c0ffee");
    w.ticket(&p, "one");
    w.ticks(2);
    assert!(w.claim(&r).is_empty());
    assert!(
        w.state
            .holds()
            .values()
            .any(|h| h.reason == HoldReason::SignIn(account("scripted")))
    );
    // "Cannot be tested" lets the work go and holds nothing.
    w.probe(account("scripted"), ProbeOutcome::Unknown("no way".into()));
    w.tick();
    assert_eq!(w.claim(&r).len(), 1);
}

#[test]
fn r24_a_refused_credential_holds_only_that_account_with_one_incident() {
    let (mut w, r) = two_accounts();
    let p = w.gated_project("app", "APP");
    for name in ["scripted", "second"] {
        w.credential(account(name), "c0ffee");
        w.probe(account(name), ProbeOutcome::Passed);
    }
    let t = w.ticket(&p, "one");
    w.ticks(2);
    let work = w.claim(&r).pop().unwrap();
    let used = w
        .state
        .attempt(&work.attempt)
        .unwrap()
        .account
        .clone()
        .unwrap();
    let held = ProbeSubject::Account(used.clone());
    let other = if used == AccountId::scripted() {
        account("second")
    } else {
        account("scripted")
    };
    w.report(&r, work.attempt, ended(AgentEnd::CredentialRejected));
    assert!(w.state.is_refused(&held));
    assert!(!w.state.is_refused(&other));
    assert_eq!(open_incidents(&w), [format!("credential:{used}")]);
    assert_eq!(w.state.ticket(&t).unwrap().work_failures(), 0);
    let needs = w.state.credential_needs(w.now);
    assert_eq!(needs.len(), 1);
    assert_eq!(needs[0].subject, held);
    assert!(matches!(needs[0].why, NeedReason::Refused { .. }));

    // Looked at every minute, and a second refusal says nothing new.
    assert!(due(&w).is_empty());
    w.pass(Span::from_minutes(1));
    assert_eq!(due(&w), std::slice::from_ref(&held));
    w.probe(held.clone(), ProbeOutcome::Rejected);
    assert_eq!(open_incidents(&w).len(), 1);
    // No answer about it never releases it.
    w.probe(held.clone(), ProbeOutcome::Unknown("unreachable".into()));
    assert!(w.state.is_refused(&held));
    w.ticks(2);
    assert!(w.claim(&r).is_empty());

    // Replaced: still held until the new one passes.
    w.credential(held.clone(), "beef");
    assert!(w.state.is_refused(&held));
    assert_eq!(due(&w), std::slice::from_ref(&held));
    w.probe(held.clone(), ProbeOutcome::Passed);
    assert!(!w.state.is_refused(&held));
    assert!(open_incidents(&w).is_empty());
    assert!(w.state.waits().is_empty());
    assert!(w.state.credential_needs(w.now).is_empty());
    w.tick();
    assert_eq!(w.claim(&r).len(), 1);
}

#[test]
fn an_answer_about_a_replaced_or_removed_credential_changes_nothing() {
    let (mut w, _) = two_accounts();
    w.credential(account("scripted"), "c0ffee");
    let old = w.state.probe_epoch(&account("scripted"));
    w.credential(account("scripted"), "beef");
    let late = Command::CredentialProbe {
        subject: account("scripted"),
        epoch: old,
        outcome: ProbeOutcome::Rejected,
    };
    w.send(late.clone());
    assert!(!w.state.is_refused(&account("scripted")));
    assert!(open_incidents(&w).is_empty());
    w.send(Command::CredentialRemoved {
        name: "runtime.scripted.api_key".into(),
    });
    w.credential(account("scripted"), "c0ffee");
    w.send(late);
    assert!(!w.state.is_refused(&account("scripted")));
}

#[test]
fn an_attempt_that_began_before_the_replacement_does_not_hold_the_new_credential() {
    let (mut w, r) = two_accounts();
    let p = w.gated_project("app", "APP");
    w.ticket(&p, "one");
    w.ticks(2);
    let work = w.claim(&r).pop().unwrap();
    let used = w
        .state
        .attempt(&work.attempt)
        .unwrap()
        .account
        .clone()
        .unwrap();
    let used = ProbeSubject::Account(used);
    w.pass(Span::from_secs(1));
    w.credential(used.clone(), "beef");
    w.report(&r, work.attempt, ended(AgentEnd::CredentialRejected));
    assert!(!w.state.is_refused(&used));
    assert!(open_incidents(&w).is_empty());
}

#[test]
fn removing_a_held_credential_ends_the_hold_and_its_incident() {
    let (mut w, _) = two_accounts();
    w.credential(account("second"), "c0ffee");
    w.probe(account("second"), ProbeOutcome::Rejected);
    assert_eq!(open_incidents(&w).len(), 1);
    w.send(Command::CredentialRemoved {
        name: "runtime.second.api_key".into(),
    });
    assert!(!w.state.is_refused(&account("second")));
    assert!(open_incidents(&w).is_empty());
    assert!(w.state.waits().is_empty());
    assert!(w.state.checks().is_empty());
}

#[test]
fn a_refused_connection_holds_the_work_of_its_projects_only() {
    let (mut w, r) = two_accounts();
    let p = w.gated_project("app", "APP");
    w.probe(local(), ProbeOutcome::Rejected);
    assert_eq!(open_incidents(&w), ["credential:forge:local"]);
    w.ticket(&p, "one");
    w.ticks(2);
    assert!(w.claim(&r).is_empty());
    assert!(!w.state.is_refused(&account("scripted")));
    w.pass(Span::from_hours(2));
    w.ticks(1);
    assert!(w.state.is_refused(&local()), "a hold outlives its wait");
    w.probe(local(), ProbeOutcome::Passed);
    w.ticks(1);
    assert_eq!(w.claim(&r).len(), 1);
}

#[test]
fn a_credential_that_ends_within_14_days_needs_the_person() {
    let (mut w, _) = two_accounts();
    let end = w.now.plus(Span::from_days(20));
    w.send(Command::CredentialSet(Box::new(NewCredential {
        name: "forge.local".into(),
        kind: "token".into(),
        subject: local(),
        fingerprint: "c0ffee".into(),
        expires_at: Some(end),
        revoke_hint: String::new(),
    })));
    assert!(w.state.credential_needs(w.now).is_empty());
    w.pass(Span::from_days(6));
    let needs = w.state.credential_needs(w.now);
    assert_eq!(needs.len(), 1);
    assert_eq!(needs[0].why, NeedReason::Ends { at: end });
}

#[test]
fn terms_are_kept_once_for_each_text_and_said_by_the_person() {
    let (mut w, _) = two_accounts();
    w.state.take_changes();
    let accept = |digest: &str| Command::AcceptTerms {
        option: "acme.subscription".into(),
        digest: digest.into(),
    };
    w.send(accept("c0ffee"));
    let first = w.now;
    let events = w.state.take_changes().events;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, EventKind::TermsAccepted.as_str());
    assert_eq!(events[0].actor, Actor::Person);
    w.pass(Span::from_days(1));
    w.send(accept("c0ffee"));
    assert!(w.state.take_changes().events.is_empty());
    assert_eq!(w.state.terms().values().next().unwrap().at, first);
    w.send(accept("beef"));
    assert_eq!(w.state.terms().len(), 2);
    w.pass(Span::from_days(4_000));
    w.send(Command::Prune);
    assert_eq!(w.state.terms().len(), 2);
}

#[test]
fn the_records_load_back_and_the_commands_replay_at_every_step() {
    let at = |n: i64| crate::time::Time::from_millis(1_800_000_000_000 + n * 61_000);
    let mut w = World::new();
    let mut commands = Vec::new();
    for (name, fingerprint) in [("scripted", "c0ffee"), ("second", "beef")] {
        w.credential(account(name), fingerprint);
    }
    let mut state = State::new(Policy::default());
    commands.extend(crate::command::tests::commands().into_iter().filter(|c| {
        matches!(
            c,
            Command::CredentialSet(_)
                | Command::AcceptTerms { .. }
                | Command::CredentialProbe { .. }
                | Command::CredentialRemoved { .. }
        )
    }));
    commands.insert(
        1,
        Command::CredentialProbe {
            subject: local(),
            epoch: 1,
            outcome: ProbeOutcome::Rejected,
        },
    );
    let mut replayed = state.clone();
    for (n, command) in commands.into_iter().enumerate() {
        let written = serde_json::to_string(&command).unwrap();
        apply(&mut state, command, at(n as i64));
        apply(
            &mut replayed,
            serde_json::from_str(&written).unwrap(),
            at(n as i64),
        );
        assert_eq!(replayed, state);
        let rows: Vec<Entity> = state
            .entity_refs()
            .iter()
            .map(|r| state.entity(r).unwrap())
            .collect();
        assert_eq!(State::load(rows), state);
        assert!(crate::invariants::check(&state).is_empty());
    }
}

#[test]
fn a_clock_set_back_does_not_stop_a_refused_sign_in_being_looked_at() {
    let (mut w, _) = two_accounts();
    w.probe(local(), ProbeOutcome::Rejected);
    assert!(due(&w).is_empty());
    w.pass(Span::from_hours(-6));
    assert_eq!(due(&w), [local()]);
}

#[test]
fn what_is_news_about_a_sign_in_is_written_down_and_a_repeat_is_not() {
    let (mut w, _) = two_accounts();
    w.state.take_changes();
    let said = |w: &mut World| -> Vec<String> {
        w.state
            .take_changes()
            .events
            .iter()
            .map(|e| e.kind.clone())
            .filter(|k| k.starts_with("credential."))
            .collect()
    };
    w.credential(account("second"), "c0ffee");
    assert_eq!(said(&mut w), ["credential.set"]);
    w.probe(account("second"), ProbeOutcome::Rejected);
    assert_eq!(said(&mut w), ["credential.probe"]);
    w.pass(Span::from_minutes(1));
    w.probe(account("second"), ProbeOutcome::Rejected);
    assert!(said(&mut w).is_empty());
    w.probe(account("second"), ProbeOutcome::Passed);
    assert_eq!(said(&mut w), ["credential.probe"]);
    w.send(Command::CredentialRemoved {
        name: "runtime.second.api_key".into(),
    });
    assert_eq!(said(&mut w), ["credential.removed"]);
}
