//! Budget (spec 04 section 9, L26, L27): usage readings and the reserve hold with its
//! self-release, the self-work share, credential probes.

use super::{Handled, refuse};
use crate::command::{AccountReading, ProbeSubject, RefusalCode, Reply};
use crate::model::attempt::Attempt;
use crate::model::event::{Actor, EventKind};

use crate::model::wait::{OnTimeout, WaitSubject};
use crate::state::State;
use crate::time::{Money, Time};
use crate::types::{AccountId, Priority};
use serde_json::json;

pub(super) fn reading(state: &mut State, reading: AccountReading, now: Time) -> Handled {
    store_reading(state, reading, now);
    Ok(Reply::Done)
}

/// Stores a reading. The hold lasts until the latest reset of a window at or above the
/// reserve; a hold already in force (a limit was hit) is kept until its own reset, and an
/// unknown reading holds nothing new.
pub(crate) fn store_reading(state: &mut State, reading: AccountReading, now: Time) {
    let reserve = state.policy().budget.reserve_for_human_percent;
    let computed = reading.reading.hold_until(reserve, now);
    let usage = state.usage_mut(&reading.account);
    let before = usage.hold_until.filter(|t| *t > now);
    let held = [before, computed].into_iter().flatten().max();
    usage.reading = reading.reading;
    usage.read_at = Some(now);
    usage.hold_until = held;
    let account = reading.account;
    state.emit(
        &format!("account/{account}"),
        EventKind::UsageReading,
        json!({}),
        Actor::Adapter,
        now,
    );
    if before.is_none() && held.is_some() {
        state.emit(
            &format!("account/{account}"),
            EventKind::UsageHold,
            json!({ "until": held.map(|t| t.to_rfc3339()) }),
            Actor::Kernel,
            now,
        );
    }
}

/// A hit usage limit: nothing starts on the account until its reset time, and a wait
/// records that this ends (L3).
pub(crate) fn hold_until_reset(
    state: &mut State,
    account: &AccountId,
    resets: Option<Time>,
    now: Time,
) -> Time {
    let until = resets
        .filter(|t| *t > now)
        .unwrap_or_else(|| now.plus(state.policy().timeouts.incident_wait));
    let usage = state.usage_mut(account);
    usage.hold_until = Some(usage.hold_until.filter(|t| *t > until).unwrap_or(until));
    let end = usage.hold_until.unwrap_or(until);
    let subject = WaitSubject::Account(account.clone());
    state.clear_waits(&subject);
    state.add_wait(
        subject,
        "the account hit its usage limit",
        end,
        OnTimeout::Requeue,
    );
    state.emit(
        &format!("account/{account}"),
        EventKind::UsageHold,
        json!({ "until": end.to_rfc3339() }),
        Actor::Kernel,
        now,
    );
    end
}

/// Ends holds whose reset time has passed: nobody has to say so.
pub(crate) fn release_due_holds(state: &mut State, now: Time) {
    let due: Vec<AccountId> = state
        .accounts()
        .values()
        .filter(|a| a.usage.hold_until.is_some_and(|t| t <= now))
        .map(|a| a.id.clone())
        .collect();
    for id in due {
        state.usage_mut(&id).hold_until = None;
        state.emit(
            &format!("account/{id}"),
            EventKind::UsageReleased,
            json!({}),
            Actor::Kernel,
            now,
        );
    }
}

pub(super) fn probe(state: &mut State, subject: &ProbeSubject, ok: bool, now: Time) -> Handled {
    match subject {
        ProbeSubject::Account(id) => {
            if state.account(id).is_none() {
                return refuse(RefusalCode::InvalidRequest, format!("no account {id}"));
            }
            state.usage_mut(id).credential_ok = ok;
            if ok {
                state.clear_waits(&WaitSubject::Account(id.clone()));
            }
            state.emit(
                &format!("account/{id}"),
                EventKind::CredentialProbe,
                json!({ "ok": ok }),
                Actor::Adapter,
                now,
            );
        }
        ProbeSubject::Forge(id) => {
            state.emit(
                &format!("forge/{id}"),
                EventKind::CredentialProbe,
                json!({ "ok": ok }),
                Actor::Adapter,
                now,
            );
        }
    }
    Ok(Reply::Done)
}

/// Agent spend (rows with a runtime account) in the trailing window.
fn window_rows(state: &State, now: Time) -> impl Iterator<Item = &crate::model::account::SpendRow> {
    let from = now.minus(state.policy().budget.window);
    state
        .spend()
        .iter()
        .filter(move |r| r.account.is_some() && r.at > from && r.at <= now)
}

fn is_kernel(state: &State, project: &crate::types::ProjectId) -> bool {
    state.project(project).is_some_and(|p| p.kernel_project)
}

/// The share of agent spend the kernel project may use: `share x max(all spend, floor)`.
pub(crate) fn self_work_cap(state: &State, now: Time) -> Money {
    let b = &state.policy().budget;
    let total = window_rows(state, now).fold(Money::ZERO, |sum, r| sum.plus(r.cost));
    total.max(b.weekly_floor).percent(b.self_work_share_percent)
}

/// Kernel-project agent spend in the window (p0 included).
pub(crate) fn kernel_spend(state: &State, now: Time) -> Money {
    window_rows(state, now)
        .filter(|r| is_kernel(state, &r.project))
        .fold(Money::ZERO, |sum, r| sum.plus(r.cost))
}

fn in_flight_kernel(state: &State) -> impl Iterator<Item = &Attempt> {
    state.attempts().values().filter(|a| {
        a.is_live()
            && a.account.is_some()
            && is_kernel(state, &a.project)
            && a.ticket
                .as_ref()
                .and_then(|t| state.ticket(t))
                .is_none_or(|t| t.priority != Priority::P0)
    })
}

/// When kernel-project agent steps (other than p0) must wait, the end of the wait: spend
/// plus a reserve for each such attempt in flight (up to its ticket's cost ceiling) is at
/// the cap. So spend never passes the cap by more than the attempt dispatched under it.
/// `None` means they may go: no hold, or a sprint is on (the share is treated as 100%).
pub(crate) fn self_work_hold(state: &State, now: Time) -> Option<Time> {
    let b = &state.policy().budget;
    if b.self_work_sprint_until.is_some_and(|t| t > now) {
        return None;
    }
    let cap = self_work_cap(state, now);
    let spent = kernel_spend(state, now);
    let reserve = in_flight_kernel(state).fold(Money::ZERO, |sum, a| {
        let profile = a
            .ticket
            .as_ref()
            .and_then(|t| state.ticket(t))
            .map_or(crate::types::Profile::Standard, |t| {
                t.plan_profile.unwrap_or(t.profile)
            });
        sum.plus(state.policy().ceiling(profile))
    });
    if spent.plus(reserve) < cap {
        return None;
    }
    if spent >= cap {
        let oldest = window_rows(state, now)
            .filter(|r| is_kernel(state, &r.project))
            .map(|r| r.at)
            .min();
        return Some(oldest.unwrap_or(now).plus(b.window));
    }
    in_flight_kernel(state)
        .filter_map(Attempt::hard_deadline)
        .min()
        .or(Some(now.plus(state.policy().timeouts.incident_wait)))
}
