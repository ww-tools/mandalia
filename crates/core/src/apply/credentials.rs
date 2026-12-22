//! Sign-ins (spec 10 section 5, R24): which credential is kept for what, the answers of its
//! probes, the hold on a refused one, and accepted terms. A value never comes here.

use super::{Handled, refuse};
use crate::command::{NewCredential, ProbeOutcome, ProbeSubject, RefusalCode, Reply};
use crate::model::credential::{Credential, CredentialCheck, TermsAccepted};
use crate::model::event::{Actor, EventKind};
use crate::model::infra::{IncidentKind, IncidentState};
use crate::model::wait::{OnTimeout, WaitSubject};
use crate::state::State;
use crate::time::Time;
use serde_json::json;

const NAME_MAX: usize = 100;
const KIND_MAX: usize = 40;
const HINT_MAX: usize = 500;
/// Short on purpose: a value pasted where its fingerprint belongs does not fit.
const FINGERPRINT_MAX: usize = 16;
const DIGEST_MAX: usize = 128;

fn is_name(text: &str, max: usize) -> bool {
    !text.is_empty()
        && text.len() <= max
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
}

fn is_hex(text: &str, max: usize) -> bool {
    !text.is_empty() && text.len() <= max && text.chars().all(|c| c.is_ascii_hexdigit())
}

fn fingerprint_of_incident(subject: &ProbeSubject) -> String {
    match subject {
        ProbeSubject::Account(id) => format!("credential:{id}"),
        ProbeSubject::Forge(id) => format!("credential:forge:{id}"),
    }
}

/// The check of a subject under a new epoch: not answered yet, and held if it was.
fn new_epoch(state: &mut State, subject: &ProbeSubject) {
    let epoch = state.meta_mut().counters.take_check();
    let refused = state.is_refused(subject);
    state.put_check(
        subject.clone(),
        CredentialCheck {
            subject: subject.clone(),
            epoch,
            refused,
            answered: None,
        },
    );
}

/// Records a credential, or replaces the one of that name. A hold stays until a probe of the
/// new one passes.
pub(super) fn set(state: &mut State, new: NewCredential, now: Time) -> Handled {
    let sound = is_name(&new.name, NAME_MAX)
        && is_name(&new.kind, KIND_MAX)
        && is_hex(&new.fingerprint, FINGERPRINT_MAX)
        && new.revoke_hint.len() <= HINT_MAX;
    if !sound {
        return refuse(
            RefusalCode::InvalidRequest,
            "That sign-in could not be saved.",
        );
    }
    let before = state.credential(&new.name).map(|c| c.subject.clone());
    let subject = new.subject.clone();
    state.emit(
        &subject.to_string(),
        EventKind::CredentialSet,
        json!({ "name": new.name, "fingerprint": new.fingerprint }),
        Actor::Person,
        now,
    );
    state.put_credential(
        new.name.clone(),
        Credential {
            name: new.name,
            kind: new.kind,
            subject: new.subject,
            fingerprint: new.fingerprint,
            set_at: now,
            last_passed: None,
            expires_at: new.expires_at,
            revoke_hint: new.revoke_hint,
        },
    );
    if let Some(left) = before.filter(|left| *left != subject) {
        lost_one(state, &left, now);
    }
    new_epoch(state, &subject);
    Ok(Reply::Done)
}

/// The subject has one credential fewer. With none left there is nothing to probe or to hold.
fn lost_one(state: &mut State, subject: &ProbeSubject, now: Time) {
    if state.credentials_of(subject).next().is_some() {
        new_epoch(state, subject);
        return;
    }
    release(state, subject, now);
    state.remove_check(subject);
}

pub(super) fn removed(state: &mut State, name: &str, now: Time) -> Handled {
    let Some(gone) = state.remove_credential(&name.to_string()) else {
        return refuse(RefusalCode::InvalidRequest, "There is no such sign-in.");
    };
    state.emit(
        &gone.subject.to_string(),
        EventKind::CredentialRemoved,
        json!({ "name": gone.name }),
        Actor::Person,
        now,
    );
    lost_one(state, &gone.subject, now);
    Ok(Reply::Done)
}

pub(super) fn accept_terms(state: &mut State, option: &str, digest: &str, now: Time) -> Handled {
    if !is_name(option, NAME_MAX) || !is_hex(digest, DIGEST_MAX) {
        return refuse(
            RefusalCode::InvalidRequest,
            "Those terms could not be recorded.",
        );
    }
    let key = format!("{option}@{digest}");
    if !state.terms().contains_key(&key) {
        state.put_terms(
            key,
            TermsAccepted {
                option: option.to_string(),
                digest: digest.to_string(),
                at: now,
            },
        );
        state.emit(
            "engine",
            EventKind::TermsAccepted,
            json!({ "option": option, "digest": digest }),
            Actor::Person,
            now,
        );
    }
    Ok(Reply::Done)
}

/// The answer of one probe. One for an earlier epoch is late and changes nothing.
pub(super) fn probe(
    state: &mut State,
    subject: &ProbeSubject,
    epoch: u64,
    outcome: &ProbeOutcome,
    now: Time,
) -> Handled {
    if let ProbeSubject::Account(id) = subject
        && state.account(id).is_none()
        && state.check(subject).is_none()
        && epoch == 0
    {
        return refuse(RefusalCode::InvalidRequest, format!("no account {id}"));
    }
    if state.probe_epoch(subject) != epoch {
        return Ok(Reply::Done);
    }
    let held_before = state.is_refused(subject);
    let new_day = !state
        .check(subject)
        .is_some_and(|c| c.answered_on_day_of(now));
    match outcome {
        ProbeOutcome::Passed => passed(state, subject, now),
        ProbeOutcome::Rejected => hold(state, subject, now),
        ProbeOutcome::Unknown(_) => {
            if let Some(check) = state.check_mut(subject) {
                check.answered = Some(now);
            }
        }
    }
    // A held one is probed every minute: only what is news is written down.
    let word = match outcome {
        ProbeOutcome::Passed => "passed",
        ProbeOutcome::Rejected => "rejected",
        ProbeOutcome::Unknown(_) => "unknown",
    };
    if new_day || held_before != state.is_refused(subject) {
        state.emit(
            &subject.to_string(),
            EventKind::CredentialProbe,
            json!({ "outcome": word }),
            Actor::Adapter,
            now,
        );
    }
    Ok(Reply::Done)
}

fn passed(state: &mut State, subject: &ProbeSubject, now: Time) {
    release(state, subject, now);
    let names: Vec<String> = state
        .credentials_of(subject)
        .map(|c| c.name.clone())
        .collect();
    if names.is_empty() {
        state.remove_check(subject);
        return;
    }
    for name in names {
        if let Some(credential) = state.credential_mut(&name) {
            credential.last_passed = Some(now);
        }
    }
    if let Some(check) = state.check_mut(subject) {
        check.answered = Some(now);
    }
}

/// Ends the hold of a subject: its wait and its incident go.
fn release(state: &mut State, subject: &ProbeSubject, now: Time) {
    if let Some(check) = state.check_mut(subject) {
        check.refused = false;
    }
    state.clear_waits(&WaitSubject::Credential(subject.clone()));
    let fingerprint = fingerprint_of_incident(subject);
    let open = state
        .incidents()
        .values()
        .find(|i| i.fingerprint == fingerprint && i.is_open())
        .map(|i| i.id);
    if let Some(id) = open {
        if let Some(incident) = state.incident_mut(&id) {
            incident.state = IncidentState::Cleared;
        }
        state.emit(
            &format!("incident/{id}"),
            EventKind::IncidentCleared,
            json!({}),
            Actor::Kernel,
            now,
        );
    }
}

/// The subject was refused: held, with a wait, and one incident while none is open. Work that
/// failed this way never counts as a work failure.
pub(crate) fn hold(state: &mut State, subject: &ProbeSubject, now: Time) {
    if state.check(subject).is_none() {
        new_epoch(state, subject);
    }
    if let Some(check) = state.check_mut(subject) {
        check.refused = true;
        check.answered = Some(now);
    }
    let waits = WaitSubject::Credential(subject.clone());
    if state.wait_for(&waits).is_none() {
        let deadline = now.plus(state.policy().timeouts.incident_wait);
        state.add_wait(
            waits,
            "the sign-in was refused: waiting until it works again",
            deadline,
            OnTimeout::Reprobe,
        );
    }
    let fingerprint = fingerprint_of_incident(subject);
    let told = state
        .incidents()
        .values()
        .any(|i| i.fingerprint == fingerprint && i.is_open());
    if !told {
        let what = match subject {
            ProbeSubject::Account(id) => format!("the account \"{id}\""),
            ProbeSubject::Forge(id) => format!("the connection \"{id}\""),
        };
        state.open_incident(
            IncidentKind::Credential,
            &fingerprint,
            &format!("The sign-in for {what} was refused. Replace it, and the work goes on."),
            vec![subject.to_string()],
            now,
        );
    }
}
