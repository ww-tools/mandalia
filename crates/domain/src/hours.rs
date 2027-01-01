//! The work hours: whether something is open now, and when next.
use chrono::{DateTime, Datelike, TimeDelta, Timelike, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum When {
    #[default]
    Any,
    Chosen,
    Never,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(deny_unknown_fields)]
pub struct Hours {
    pub when: When,
    /// The chosen hours, 0 to 23, of each day from Monday.
    #[serde(default)]
    pub days: [Vec<u8>; 7],
    /// The person said "Work now": open until then.
    #[serde(default)]
    pub lifted_until: Option<DateTime<Utc>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(default, deny_unknown_fields)]
pub struct WorkHours {
    /// The person's time zone, as `Europe/Berlin`. Empty until the hours are first saved.
    pub zone: String,
    pub tickets: Hours,
    pub hunts: Hours,
}

/// As it was before there were hours: tickets at any time, and no hunt by itself.
impl Default for WorkHours {
    fn default() -> Self {
        WorkHours { zone: String::new(), tickets: Hours::default(), hunts: Hours { when: When::Never, ..Hours::default() } }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Tickets,
    Hunts,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Open {
    pub now: bool,
    /// When it goes on. None while open, and when no hour is chosen.
    pub next: Option<DateTime<Utc>>,
}

fn tz(zone: &str) -> Tz {
    zone.parse().unwrap_or(Tz::UTC)
}

/// The one answer to "is this open now, and when next". It asks the clock of the zone, so a change
/// of the clocks or a computer that slept needs nothing of its own.
pub fn open(hours: &Hours, zone: &str, now: DateTime<Utc>) -> Open {
    let tz = tz(zone);
    let chosen = |at: DateTime<Utc>| {
        let at = at.with_timezone(&tz);
        hours.when == When::Chosen && hours.days[at.weekday().num_days_from_monday() as usize].iter().any(|h| u32::from(*h) == at.hour())
    };
    if hours.when == When::Any || hours.lifted_until.is_some_and(|t| now < t) || chosen(now) {
        return Open { now: true, next: None };
    }
    // Every zone is a number of quarter hours from UTC. Two weeks reach past an hour the clocks leave out.
    let first = now.timestamp().div_euclid(900) + 1;
    Open { now: false, next: (first..first + 15 * 96).filter_map(|q| DateTime::from_timestamp(q * 900, 0)).find(|at| chosen(*at)) }
}

/// Whether a round of a hunt that mandalia started may begin: in the hours, and not in their
/// last 30 minutes.
pub fn round_may_begin(hours: &Hours, zone: &str, now: DateTime<Utc>) -> bool {
    hours.when != When::Never && open(hours, zone, now).now && open(hours, zone, now + TimeDelta::minutes(30)).now
}

/// A time as the clock of the zone shows it, such as `Tue 22:00`.
pub fn local(zone: &str, at: DateTime<Utc>) -> String {
    at.with_timezone(&tz(zone)).format("%a %H:%M").to_string()
}

impl WorkHours {
    pub fn check(&self) -> Result<(), String> {
        if !self.zone.is_empty() && self.zone.parse::<Tz>().is_err() {
            return Err(format!("{} is not a time zone.", self.zone));
        }
        if [&self.tickets, &self.hunts].iter().any(|h| h.days.iter().flatten().any(|h| *h > 23)) {
            return Err("An hour is a number from 0 to 23.".into());
        }
        Ok(())
    }

    pub fn of(&mut self, purpose: Purpose) -> &mut Hours {
        match purpose {
            Purpose::Tickets => &mut self.tickets,
            Purpose::Hunts => &mut self.hunts,
        }
    }

    /// Lifts the hours until the next chosen one begins, or takes that back. With no hour chosen
    /// it holds until taken back.
    pub fn work_now(&mut self, purpose: Purpose, on: bool, now: DateTime<Utc>) {
        let zone = self.zone.clone();
        let hours = self.of(purpose);
        hours.lifted_until = None;
        if on {
            hours.lifted_until = Some(open(hours, &zone, now).next.unwrap_or(now + TimeDelta::days(3650)));
        }
    }

    /// Changed hours count at once: what was lifted for the old ones ends.
    pub fn changed_from(&mut self, old: &WorkHours) {
        for purpose in [Purpose::Tickets, Purpose::Hunts] {
            let (zone, mut old) = (old.zone == self.zone, old.clone());
            let (old, new) = (old.of(purpose), self.of(purpose));
            new.lifted_until = old.lifted_until.filter(|_| zone && old.when == new.when && old.days == new.days);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: &str) -> DateTime<Utc> {
        time.parse().unwrap()
    }

    fn every_day(hours: &[u8]) -> Hours {
        Hours { when: When::Chosen, days: std::array::from_fn(|_| hours.to_vec()), lifted_until: None }
    }

    #[test]
    fn hours_hold_over_midnight_and_clock_changes() {
        let nights = every_day(&[22, 23, 0, 1, 2, 3, 4, 5, 6, 7]);
        let is = |h: &Hours, time| open(h, "Europe/Berlin", at(time));
        // In winter Berlin is one hour ahead of UTC.
        assert_eq!(is(&nights, "2026-12-30T20:59:00Z"), Open { now: false, next: Some(at("2026-12-30T21:00:00Z")) });
        for open_at in ["2026-12-30T21:00:00Z", "2026-12-30T23:00:00Z", "2026-12-31T06:59:00Z"] {
            assert!(is(&nights, open_at).now, "{open_at}");
        }
        assert_eq!(is(&nights, "2026-12-31T07:00:00Z").next, Some(at("2026-12-31T21:00:00Z")));
        // A day's hours are that day's: Friday's late hour does not open Saturday's.
        let mut friday = every_day(&[]);
        friday.days[4] = vec![23];
        assert!(is(&friday, "2027-01-01T22:30:00Z").now);
        assert_eq!(is(&friday, "2027-01-01T23:00:00Z").next, Some(at("2027-01-08T22:00:00Z")));
        // Spring: 2 to 3 does not happen on 2027-03-28, so the next 2 o'clock is a day later.
        let two = every_day(&[2]);
        assert_eq!(is(&two, "2027-03-28T00:30:00Z").next, Some(at("2027-03-29T00:00:00Z")));
        // Autumn: 2 to 3 happens twice on 2027-10-31, and is open both times.
        assert!(is(&two, "2027-10-31T00:30:00Z").now && is(&two, "2027-10-31T01:30:00Z").now);
        assert!(!is(&two, "2027-10-31T02:00:00Z").now);
        // The same clock time means another moment in summer.
        let morning = every_day(&[8]);
        assert_eq!(is(&morning, "2027-07-01T00:00:00Z").next, Some(at("2027-07-01T06:00:00Z")));
        // A zone half an hour off.
        assert_eq!(open(&morning, "Asia/Kolkata", at("2027-07-01T00:00:00Z")).next, Some(at("2027-07-01T02:30:00Z")));
    }

    #[test]
    fn no_round_begins_in_the_last_half_hour() {
        let night = every_day(&[22, 23]);
        let may = |time| round_may_begin(&night, "UTC", at(time));
        assert!(may("2026-12-30T22:00:00Z") && may("2026-12-30T22:45:00Z") && may("2026-12-30T23:29:00Z"));
        assert!(!may("2026-12-30T23:30:00Z") && !may("2026-12-30T21:59:00Z"));
        assert!(round_may_begin(&Hours::default(), "UTC", at("2026-12-30T23:59:00Z")));
        let never = Hours { when: When::Never, lifted_until: Some(at("2027-01-01T00:00:00Z")), ..Hours::default() };
        assert!(!round_may_begin(&never, "UTC", at("2026-12-30T12:00:00Z")));
    }

    #[test]
    fn work_now_lasts_until_the_next_chosen_hour_and_ends_with_a_change() {
        let now = at("2026-12-30T12:00:00Z");
        let mut w = WorkHours { tickets: every_day(&[22]), ..WorkHours::default() };
        w.work_now(Purpose::Tickets, true, now);
        assert_eq!(w.tickets.lifted_until, Some(at("2026-12-30T22:00:00Z")));
        assert!(open(&w.tickets, "", now).now);
        let mut same = w.clone();
        same.tickets.lifted_until = None;
        same.changed_from(&w);
        assert_eq!(same, w);
        let mut other = w.clone();
        other.tickets = every_day(&[23]);
        other.changed_from(&w);
        assert_eq!(other.tickets.lifted_until, None);
        w.work_now(Purpose::Tickets, false, now);
        assert!(!open(&w.tickets, "", now).now);
        // With no hour chosen it holds until taken back.
        assert_eq!(open(&w.hunts, "", now), Open { now: false, next: None });
        w.work_now(Purpose::Hunts, true, now);
        assert!(open(&w.hunts, "", at("2030-01-01T00:00:00Z")).now);
    }
}
