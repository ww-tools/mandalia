//! Five-field cron (minute, hour, day of month, month, day of week) evaluated in
//! UTC or a fixed offset. Written here so the domain needs no time library and a
//! schedule's next firing is a pure function of the expression and the time.

use crate::time::{Span, Time, civil_from_days, weekday_of_days};
use serde::{Deserialize, Serialize};
use std::fmt;

/// A cron expression that did not parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CronError(pub String);

impl fmt::Display for CronError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CronError {}

/// The zone a schedule's wall-clock fields are read in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Zone {
    Utc,
    /// Minutes east of UTC, at most 23:59 either way.
    Fixed(i32),
}

impl Zone {
    /// `UTC`, `Z`, `+02:00`, `-0530`.
    pub fn parse(text: &str) -> Result<Zone, CronError> {
        let bad = || {
            CronError(format!(
                "not a time zone (UTC or a fixed offset like +02:00): {text:?}"
            ))
        };
        if text.eq_ignore_ascii_case("utc") || text == "Z" {
            return Ok(Zone::Utc);
        }
        let sign = match text.chars().next() {
            Some('+') => 1,
            Some('-') => -1,
            _ => return Err(bad()),
        };
        let digits: String = text[1..].chars().filter(|c| *c != ':').collect();
        let well_formed = digits.len() == 4
            && digits.chars().all(|c| c.is_ascii_digit())
            && (text.len() == 5 || (text.len() == 6 && text.as_bytes()[3] == b':'));
        if !well_formed {
            return Err(bad());
        }
        let hours: i32 = digits[..2].parse().map_err(|_| bad())?;
        let minutes: i32 = digits[2..].parse().map_err(|_| bad())?;
        if hours > 23 || minutes > 59 {
            return Err(bad());
        }
        let total = sign * (hours * 60 + minutes);
        Ok(if total == 0 {
            Zone::Utc
        } else {
            Zone::Fixed(total)
        })
    }

    fn offset(self) -> Span {
        match self {
            Zone::Utc => Span::ZERO,
            Zone::Fixed(minutes) => Span::from_minutes(i64::from(minutes)),
        }
    }
}

impl TryFrom<String> for Zone {
    type Error = CronError;
    fn try_from(text: String) -> Result<Zone, CronError> {
        Zone::parse(&text)
    }
}

impl From<Zone> for String {
    fn from(zone: Zone) -> String {
        zone.to_string()
    }
}

impl fmt::Display for Zone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Zone::Utc => f.write_str("UTC"),
            Zone::Fixed(minutes) => {
                let sign = if *minutes < 0 { '-' } else { '+' };
                write!(
                    f,
                    "{sign}{:02}:{:02}",
                    minutes.abs() / 60,
                    minutes.abs() % 60
                )
            }
        }
    }
}

/// A parsed five-field expression. Serialises as its source text.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Cron {
    source: String,
    minutes: u64,
    hours: u32,
    days: u32,
    months: u16,
    weekdays: u8,
    day_any: bool,
    weekday_any: bool,
}

const MONTH_NAMES: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const DAY_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

struct Field<'a> {
    name: &'static str,
    min: u32,
    max: u32,
    names: &'a [&'a str],
    /// The first name's number (months start at 1, days at 0).
    names_from: u32,
}

impl Field<'_> {
    fn value(&self, text: &str) -> Result<u32, CronError> {
        let lower = text.to_ascii_lowercase();
        let number = match self.names.iter().position(|n| *n == lower) {
            Some(i) => self.names_from + i as u32,
            None => lower.parse::<u32>().map_err(|_| {
                CronError(format!("{}: {text:?} is not a number or name", self.name))
            })?,
        };
        if number < self.min || number > self.max {
            return Err(CronError(format!(
                "{}: {number} is outside {} to {}",
                self.name, self.min, self.max
            )));
        }
        Ok(number)
    }

    /// The set of values a field allows, as bits, and whether it began with `*`.
    fn parse(&self, text: &str) -> Result<(u64, bool), CronError> {
        let mut bits = 0_u64;
        for part in text.split(',') {
            let (range, step) = match part.split_once('/') {
                Some((range, step)) => {
                    let step: u32 =
                        step.parse().ok().filter(|s| *s > 0).ok_or_else(|| {
                            CronError(format!("{}: bad step in {part:?}", self.name))
                        })?;
                    (range, step)
                }
                None => (part, 1),
            };
            let (low, high) = if range == "*" {
                (self.min, self.max)
            } else if let Some((a, b)) = range.split_once('-') {
                (self.value(a)?, self.value(b)?)
            } else {
                let start = self.value(range)?;
                (start, if part.contains('/') { self.max } else { start })
            };
            if low > high {
                return Err(CronError(format!(
                    "{}: range {part:?} runs backwards",
                    self.name
                )));
            }
            let mut v = low;
            while v <= high {
                bits |= 1 << v;
                v += step;
            }
        }
        Ok((bits, text.starts_with('*')))
    }
}

impl Cron {
    pub fn parse(text: &str) -> Result<Cron, CronError> {
        let parts: Vec<&str> = text.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = parts.as_slice() else {
            return Err(CronError(format!(
                "a schedule needs five fields (minute hour day month weekday), got {}",
                parts.len()
            )));
        };
        let field = |name, min, max, names, names_from| Field {
            name,
            min,
            max,
            names,
            names_from,
        };
        let (minutes, _) = field("minute", 0, 59, &[], 0).parse(minute)?;
        let (hours, _) = field("hour", 0, 23, &[], 0).parse(hour)?;
        let (days, day_any) = field("day of month", 1, 31, &[], 1).parse(day)?;
        let (months, _) = field("month", 1, 12, &MONTH_NAMES, 1).parse(month)?;
        let (mut weekdays, weekday_any) =
            field("day of week", 0, 7, &DAY_NAMES, 0).parse(weekday)?;
        if weekdays & (1 << 7) != 0 {
            weekdays = (weekdays & !(1 << 7)) | 1;
        }
        Ok(Cron {
            source: parts.join(" "),
            minutes,
            hours: hours as u32,
            days: days as u32,
            months: months as u16,
            weekdays: weekdays as u8,
            day_any,
            weekday_any,
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    fn day_matches(&self, days_since_epoch: i64) -> bool {
        let (_, month, day) = civil_from_days(days_since_epoch);
        if self.months & (1 << month) == 0 {
            return false;
        }
        let by_day = self.days & (1 << day) != 0;
        let by_weekday = self.weekdays & (1 << weekday_of_days(days_since_epoch)) != 0;
        match (self.day_any, self.weekday_any) {
            (true, true) => true,
            (true, false) => by_weekday,
            (false, true) => by_day,
            (false, false) => by_day || by_weekday,
        }
    }

    /// The first firing strictly after `after`, or `None` if the expression never
    /// fires in the next nine years (for example the 31st of February).
    pub(crate) fn next_after(&self, after: Time, zone: Zone) -> Option<Time> {
        let offset = zone.offset().millis();
        let local_minute = after.millis().saturating_add(offset).div_euclid(60_000) + 1;
        let first_day = local_minute.div_euclid(1_440);
        for ahead in 0..(366 * 9) {
            let day = first_day + ahead;
            let from_minute = if ahead == 0 {
                local_minute.rem_euclid(1_440) as u32
            } else {
                0
            };
            if self.day_matches(day)
                && let Some(minute_of_day) = self.first_minute_from(from_minute)
            {
                let local = (day * 1_440 + i64::from(minute_of_day)) * 60_000;
                return Some(Time::from_millis(local - offset));
            }
        }
        None
    }

    fn first_minute_from(&self, from: u32) -> Option<u32> {
        (from..1_440)
            .find(|m| self.hours & (1 << (m / 60)) != 0 && self.minutes & (1 << (m % 60)) != 0)
    }
}

impl TryFrom<String> for Cron {
    type Error = CronError;
    fn try_from(text: String) -> Result<Cron, CronError> {
        Cron::parse(&text)
    }
}

impl From<Cron> for String {
    fn from(cron: Cron) -> String {
        cron.source
    }
}

impl fmt::Display for Cron {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.source)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Time {
        Time::parse_rfc3339(text).unwrap()
    }

    fn next(cron: &str, after: &str) -> String {
        Cron::parse(cron)
            .unwrap()
            .next_after(at(after), Zone::Utc)
            .map(Time::to_rfc3339)
            .unwrap_or_else(|| "never".to_string())
    }

    #[test]
    fn every_minute_moves_to_the_next_minute() {
        assert_eq!(
            next("* * * * *", "2027-01-01T00:00:00Z"),
            "2027-01-01T00:01:00Z"
        );
        assert_eq!(
            next("* * * * *", "2027-01-01T00:00:59.999Z"),
            "2027-01-01T00:01:00Z"
        );
    }

    #[test]
    fn a_firing_is_strictly_after_the_given_time() {
        assert_eq!(
            next("0 3 * * *", "2027-01-01T03:00:00Z"),
            "2027-01-02T03:00:00Z"
        );
        assert_eq!(
            next("0 3 * * *", "2027-01-01T02:59:59Z"),
            "2027-01-01T03:00:00Z"
        );
    }

    #[test]
    fn month_ends_skip_short_months() {
        assert_eq!(
            next("0 0 31 * *", "2027-01-31T00:00:00Z"),
            "2027-03-31T00:00:00Z"
        );
        assert_eq!(
            next("0 12 30 * *", "2027-02-01T00:00:00Z"),
            "2027-03-30T12:00:00Z"
        );
        assert_eq!(
            next("0 0 29 2 *", "2027-01-01T00:00:00Z"),
            "2028-02-29T00:00:00Z"
        );
        assert_eq!(next("0 0 31 2 *", "2027-01-01T00:00:00Z"), "never");
    }

    #[test]
    fn year_end_rolls_over() {
        assert_eq!(
            next("59 23 31 12 *", "2027-12-31T23:59:00Z"),
            "2028-12-31T23:59:00Z"
        );
        assert_eq!(
            next("0 0 1 1 *", "2027-12-31T23:59:59Z"),
            "2028-01-01T00:00:00Z"
        );
    }

    #[test]
    fn day_of_week_selects_days() {
        // 2027-01-01 is a Friday.
        assert_eq!(
            next("30 2 * * 1-5", "2027-01-01T02:30:00Z"),
            "2027-01-04T02:30:00Z"
        );
        assert_eq!(
            next("0 9 * * sun", "2027-01-01T00:00:00Z"),
            "2027-01-03T09:00:00Z"
        );
        assert_eq!(
            next("0 9 * * 7", "2027-01-01T00:00:00Z"),
            "2027-01-03T09:00:00Z"
        );
        assert_eq!(
            next("0 9 * * 0", "2027-01-01T00:00:00Z"),
            "2027-01-03T09:00:00Z"
        );
    }

    #[test]
    fn day_and_weekday_both_restricted_means_either() {
        // The 15th, or any Monday.
        assert_eq!(
            next("0 0 15 * 1", "2027-01-01T00:00:00Z"),
            "2027-01-04T00:00:00Z"
        );
        assert_eq!(
            next("0 0 15 * 1", "2027-01-11T00:00:00Z"),
            "2027-01-15T00:00:00Z"
        );
    }

    #[test]
    fn lists_ranges_and_steps() {
        assert_eq!(
            next("*/15 * * * *", "2027-01-01T00:14:00Z"),
            "2027-01-01T00:15:00Z"
        );
        assert_eq!(
            next("5,35 8-9 * * *", "2027-01-01T08:35:00Z"),
            "2027-01-01T09:05:00Z"
        );
        assert_eq!(
            next("0 0 * jan-mar/2 *", "2027-01-31T00:00:00Z"),
            "2027-03-01T00:00:00Z"
        );
        assert_eq!(
            next("10/20 0 * * *", "2027-01-01T00:10:00Z"),
            "2027-01-01T00:30:00Z"
        );
    }

    #[test]
    fn fixed_offsets_shift_the_wall_clock() {
        let cron = Cron::parse("0 3 * * *").unwrap();
        let zone = Zone::parse("+02:00").unwrap();
        let after = at("2027-01-01T00:00:00Z");
        assert_eq!(
            cron.next_after(after, zone),
            Some(at("2027-01-01T01:00:00Z"))
        );
        let west = Zone::parse("-05:30").unwrap();
        assert_eq!(
            cron.next_after(after, west),
            Some(at("2027-01-01T08:30:00Z"))
        );
        // 22:45Z is 23:45 local: the 23:30 firing of the 31st has passed, the next is in March.
        let late = Cron::parse("30 23 31 * *").unwrap();
        let plus1 = Zone::parse("+01:00").unwrap();
        assert_eq!(
            late.next_after(at("2027-01-31T22:45:00Z"), plus1),
            Some(at("2027-03-31T22:30:00Z"))
        );
    }

    #[test]
    fn refuses_bad_expressions() {
        for text in [
            "",
            "* * * *",
            "* * * * * *",
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * * 13 *",
            "* * * * 8",
            "*/0 * * * *",
            "5-1 * * * *",
            "a * * * *",
            "* * * foo *",
        ] {
            assert!(Cron::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn zones_parse_and_print() {
        assert_eq!(Zone::parse("UTC"), Ok(Zone::Utc));
        assert_eq!(Zone::parse("+00:00"), Ok(Zone::Utc));
        assert_eq!(Zone::parse("+0200").unwrap().to_string(), "+02:00");
        for text in ["", "CET", "+2", "+24:00", "+02:60", "02:00"] {
            assert!(Zone::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn serialises_as_text() {
        let cron = Cron::parse("0  3 * * *").unwrap();
        assert_eq!(serde_json::to_string(&cron).unwrap(), "\"0 3 * * *\"");
        let back: Cron = serde_json::from_str("\"0 3 * * *\"").unwrap();
        assert_eq!(back, cron);
        assert!(serde_json::from_str::<Cron>("\"nope\"").is_err());
        assert_eq!(
            serde_json::to_string(&Zone::Fixed(-90)).unwrap(),
            "\"-01:30\""
        );
    }
}
