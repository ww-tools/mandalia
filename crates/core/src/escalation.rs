//! Escalation and stop-loss (spec 04 section 5, L19) and the environment backoff
//! (spec 04 section 3). Both are pure functions of a count and the policy.

use crate::policy::{Backoff, Escalation, Policy};
use crate::time::{Money, Span};
use crate::types::Profile;

/// What to do after a work failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextMove {
    /// Rework at the same profile.
    Rework,
    /// Rework one profile up.
    RaiseProfile,
    /// Run one `diagnose` step at the large profile.
    Diagnose,
    /// The plan from the diagnosis, at the profile it named.
    FollowDiagnosis,
    /// Stop: a person decides.
    Park,
}

/// The move after the ticket's `failures`-th work failure (counting this one).
pub fn after_work_failure(failures: u32, policy: &Policy) -> NextMove {
    let Escalation {
        escalate_at,
        diagnose_at,
        park_at,
    } = policy.escalation;
    if failures >= park_at {
        NextMove::Park
    } else if failures == diagnose_at {
        NextMove::Diagnose
    } else if failures > diagnose_at {
        NextMove::FollowDiagnosis
    } else if failures >= escalate_at {
        NextMove::RaiseProfile
    } else {
        NextMove::Rework
    }
}

/// True when the ticket has spent its profile's ceiling: it parks at any time.
pub(crate) fn over_ceiling(cost: Money, profile: Profile, policy: &Policy) -> bool {
    cost >= policy.ceiling(profile)
}

/// How long to wait before the `n`-th environment retry in a row (n starts at 1):
/// the base, doubling each time, never above the cap.
pub fn backoff(in_a_row: u32, rule: &Backoff) -> Span {
    let doublings = in_a_row.saturating_sub(1).min(40);
    let mut wait = rule.base;
    for _ in 0..doublings {
        wait = wait.times(2);
        if wait >= rule.cap {
            return rule.cap;
        }
    }
    wait.min(rule.cap)
}

/// After this many environment failures in a row the step stops retrying blindly:
/// one incident, and a wait bounded by a deadline.
pub(crate) fn backoff_exhausted(in_a_row: u32, rule: &Backoff) -> bool {
    in_a_row >= rule.incident_after
}

/// True when a connection should now be an incident: it failed `in_a_row` times in a row, or
/// it has not answered for `down_for`, whichever comes first (spec 07 section 4, R9).
pub fn outage_exhausted(in_a_row: u32, down_for: Span, rule: &Backoff) -> bool {
    backoff_exhausted(in_a_row, rule) || down_for >= rule.outage_after
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn l19_the_default_ladder() {
        let p = Policy::default();
        let moves: Vec<NextMove> = (0..=7).map(|n| after_work_failure(n, &p)).collect();
        assert_eq!(
            moves,
            vec![
                NextMove::Rework,
                NextMove::Rework,
                NextMove::RaiseProfile,
                NextMove::Diagnose,
                NextMove::FollowDiagnosis,
                NextMove::FollowDiagnosis,
                NextMove::Park,
                NextMove::Park,
            ]
        );
    }

    #[test]
    fn l19_the_cost_ceiling_parks_at_any_time() {
        let p = Policy::default();
        assert!(!over_ceiling(Money::from_units(2), Profile::Small, &p));
        assert!(over_ceiling(Money::from_units(3), Profile::Small, &p));
        assert!(!over_ceiling(Money::from_units(3), Profile::Standard, &p));
    }

    #[test]
    fn backoff_doubles_from_thirty_seconds_to_thirty_minutes() {
        let rule = Backoff::default();
        let secs: Vec<i64> = (1..=9).map(|n| backoff(n, &rule).secs()).collect();
        assert_eq!(secs, vec![30, 60, 120, 240, 480, 960, 1_800, 1_800, 1_800]);
        assert_eq!(backoff(0, &rule), Span::from_secs(30));
        assert_eq!(backoff(u32::MAX, &rule), Span::from_minutes(30));
    }

    #[test]
    fn six_in_a_row_is_an_incident() {
        let rule = Backoff::default();
        assert!(!backoff_exhausted(5, &rule));
        assert!(backoff_exhausted(6, &rule));
    }

    #[test]
    fn r09_an_outage_is_an_incident_after_six_in_a_row_or_five_minutes_whichever_is_first() {
        let rule = Backoff::default();
        assert!(rule.outage_after < Span::from_minutes(10));
        assert!(!outage_exhausted(2, Span::from_minutes(4), &rule));
        assert!(outage_exhausted(2, Span::from_minutes(5), &rule));
        assert!(outage_exhausted(6, Span::from_secs(30), &rule));
        assert!(!outage_exhausted(5, Span::ZERO, &rule));
    }

    proptest! {
        // enforces: L19
        #[test]
        fn l19_the_ladder_holds_for_any_valid_thresholds(
            escalate in 1_u32..10, gap1 in 0_u32..10, gap2 in 1_u32..10, n in 0_u32..40,
        ) {
            let p = Policy {
                escalation: Escalation { escalate_at: escalate, diagnose_at: escalate + gap1, park_at: escalate + gap1 + gap2 },
                ..Policy::default()
            };
            prop_assert!(p.validate().is_empty());
            let e = &p.escalation;
            let mv = after_work_failure(n, &p);
            // Park from the cap on, and only then.
            prop_assert_eq!(mv == NextMove::Park, n >= e.park_at);
            // Diagnose exactly once, at its threshold, and never at or past the cap.
            prop_assert_eq!(mv == NextMove::Diagnose, n == e.diagnose_at && n < e.park_at);
            // Before the escalation threshold the profile never changes.
            if n < e.escalate_at {
                prop_assert_eq!(mv, NextMove::Rework);
            }
            // The ladder never goes back down: a later failure is at least as severe.
            let rank = |m: NextMove| match m {
                NextMove::Rework => 0,
                NextMove::RaiseProfile => 1,
                NextMove::Diagnose => 2,
                NextMove::FollowDiagnosis => 3,
                NextMove::Park => 4,
            };
            prop_assert!(rank(after_work_failure(n + 1, &p)) >= rank(mv));
        }

        #[test]
        fn backoff_never_shrinks_and_never_passes_the_cap(n in 0_u32..200) {
            let rule = Backoff::default();
            let now = backoff(n, &rule);
            prop_assert!(now >= rule.base && now <= rule.cap);
            prop_assert!(backoff(n.saturating_add(1), &rule) >= now);
        }
    }
}
