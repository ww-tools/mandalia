//! Usage readings per runtime account, and the spend ledger (spec 04 section 9).

use crate::model::attempt::OutcomeClass;
use crate::time::{Money, Time};
use crate::types::{AccountId, AttemptId, Profile, ProjectId, TicketId};
use serde::{Deserialize, Serialize};

/// One usage window: how much is used and when it resets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageWindow {
    pub name: String,
    pub percent: u32,
    pub resets: Time,
}

/// What a meter reported. An unknown reading is `Unknown`, never a guess.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reading {
    Windows(Vec<UsageWindow>),
    Money(Money),
    Unknown,
}

impl Reading {
    /// The time a hold lasts until: when any window is at or above `100 - reserve_percent`
    /// and has not reset yet, the latest such reset. Money and unknown readings hold nothing.
    pub fn hold_until(&self, reserve_percent: u32, now: Time) -> Option<Time> {
        let limit = 100_u32.saturating_sub(reserve_percent);
        match self {
            Reading::Windows(windows) => windows
                .iter()
                .filter(|w| w.percent >= limit && w.resets > now)
                .map(|w| w.resets)
                .max(),
            Reading::Money(_) | Reading::Unknown => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub reading: Reading,
    pub read_at: Option<Time>,
    pub hold_until: Option<Time>,
    pub credential_ok: bool,
}

impl Usage {
    pub fn unknown() -> Usage {
        Usage {
            reading: Reading::Unknown,
            read_at: None,
            hold_until: None,
            credential_ok: true,
        }
    }

    /// True when no new agent step may start on this account.
    pub(crate) fn is_held(&self, now: Time) -> bool {
        !self.credential_ok || self.hold_until.is_some_and(|until| until > now)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: AccountId,
    pub usage: Usage,
}

/// One row per attempt: every metric is a query over these.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpendRow {
    pub attempt: AttemptId,
    pub ticket: Option<TicketId>,
    pub project: ProjectId,
    /// The step's name, for example `implement` or `review`.
    pub step_kind: String,
    pub profile: Option<Profile>,
    pub account: Option<AccountId>,
    pub brief_version: u32,
    pub cost: Money,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub outcome: OutcomeClass,
    pub at: Time,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Span;

    fn windows(percent: u32, resets: i64) -> Reading {
        Reading::Windows(vec![UsageWindow {
            name: "five_hour".into(),
            percent,
            resets: Time::from_millis(resets),
        }])
    }

    #[test]
    fn a_window_at_the_reserve_holds_until_its_reset() {
        let now = Time::from_millis(1_000);
        assert_eq!(
            windows(80, 5_000).hold_until(20, now),
            Some(Time::from_millis(5_000))
        );
        assert_eq!(windows(79, 5_000).hold_until(20, now), None);
        assert_eq!(windows(100, 500).hold_until(20, now), None);
    }

    #[test]
    fn the_latest_reset_of_the_held_windows_wins() {
        let r = Reading::Windows(vec![
            UsageWindow {
                name: "a".into(),
                percent: 90,
                resets: Time::from_millis(4_000),
            },
            UsageWindow {
                name: "b".into(),
                percent: 95,
                resets: Time::from_millis(9_000),
            },
            UsageWindow {
                name: "c".into(),
                percent: 10,
                resets: Time::from_millis(99_000),
            },
        ]);
        assert_eq!(
            r.hold_until(20, Time::EPOCH),
            Some(Time::from_millis(9_000))
        );
    }

    #[test]
    fn an_unknown_reading_holds_nothing() {
        assert_eq!(Reading::Unknown.hold_until(20, Time::EPOCH), None);
        assert_eq!(
            Reading::Money(Money::from_units(5)).hold_until(20, Time::EPOCH),
            None
        );
        assert!(!Usage::unknown().is_held(Time::EPOCH));
    }

    #[test]
    fn accounts_and_spend_rows_round_trip() {
        let account = Account {
            id: AccountId::scripted(),
            usage: Usage {
                reading: windows(50, 9),
                read_at: Some(Time::EPOCH),
                hold_until: None,
                credential_ok: true,
            },
        };
        assert_eq!(
            serde_json::from_str::<Account>(&serde_json::to_string(&account).unwrap()).unwrap(),
            account
        );
        let row = SpendRow {
            attempt: AttemptId::new(1),
            ticket: None,
            project: ProjectId::parse("app").unwrap(),
            step_kind: "implement".into(),
            profile: Some(Profile::Large),
            account: Some(AccountId::scripted()),
            brief_version: 1,
            cost: Money::from_micros(12),
            tokens_in: 1,
            tokens_out: 2,
            outcome: OutcomeClass::Work,
            at: Time::EPOCH,
        };
        assert_eq!(
            serde_json::from_str::<SpendRow>(&serde_json::to_string(&row).unwrap()).unwrap(),
            row
        );
    }

    #[test]
    fn a_rejected_credential_holds_until_it_probes_ok() {
        let mut u = Usage::unknown();
        u.credential_ok = false;
        assert!(u.is_held(Time::EPOCH));
        u.credential_ok = true;
        u.hold_until = Some(Time::EPOCH.plus(Span::from_secs(1)));
        assert!(u.is_held(Time::EPOCH));
        assert!(!u.is_held(Time::EPOCH.plus(Span::from_secs(1))));
    }
}
