//! How a milestone stands, and when it is likely to be ready. Nothing of it is stored but the day
//! it was finished.
use chrono::{NaiveDate, TimeDelta};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum MilestoneState {
    #[default]
    NotStarted,
    GoingOn,
    Finished,
}

/// `begun`: work on one of its tickets has started.
pub fn state(finished: bool, starts_on: Option<NaiveDate>, today: NaiveDate, begun: bool) -> MilestoneState {
    match () {
        () if finished => MilestoneState::Finished,
        () if begun || starts_on.is_some_and(|d| d <= today) => MilestoneState::GoingOn,
        () => MilestoneState::NotStarted,
    }
}

/// The days the pace is taken from, and the fewest that say something.
pub const PACE_DAYS: i64 = 14;
const TOO_FEW: i64 = 5;

/// The day by which `left` points are done, at the pace of the last two weeks: `finished` points
/// in them, of a product that is `age` days old. None when that pace says nothing.
pub fn ready_on(left: i64, finished: i64, age: i64, today: NaiveDate) -> Option<NaiveDate> {
    let days = age.min(PACE_DAYS);
    if left <= 0 || finished <= 0 || days < TOO_FEW {
        return None;
    }
    let more = left.checked_mul(days)?.checked_add(finished - 1)? / finished;
    today.checked_add_signed(TimeDelta::try_days(more)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2030, 1, d).unwrap_or_default()
    }

    #[test]
    fn a_milestone_is_going_on_from_its_first_day_or_its_first_work() {
        use MilestoneState::{Finished, GoingOn, NotStarted};
        assert_eq!(state(false, None, day(5), false), NotStarted);
        assert_eq!(state(false, Some(day(6)), day(5), false), NotStarted);
        assert_eq!(state(false, Some(day(5)), day(5), false), GoingOn);
        assert_eq!(state(false, Some(day(6)), day(5), true), GoingOn);
        assert_eq!(state(true, Some(day(6)), day(5), false), Finished);
    }

    #[test]
    fn the_day_it_is_ready_follows_the_pace_of_two_weeks() {
        // 7 points in 14 days: 3 points take 6 days.
        assert_eq!(ready_on(3, 7, 30, day(1)), Some(day(7)));
        // A young product is measured over its own days.
        assert_eq!(ready_on(4, 7, 7, day(1)), Some(day(5)));
        assert_eq!((ready_on(3, 0, 30, day(1)), ready_on(0, 7, 30, day(1)), ready_on(3, 7, 4, day(1))), (None, None, None));
    }
}
