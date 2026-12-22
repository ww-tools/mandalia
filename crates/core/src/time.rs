//! Time, spans and money. The domain never reads a clock: a `Time` is always
//! handed in. Arithmetic is by method only, saturating, so it cannot panic.

use serde::{Deserialize, Serialize};
use std::fmt;

/// A moment: milliseconds since the Unix epoch.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Time(i64);

/// A length of time in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Span(i64);

/// An amount of money in millionths of the currency unit. Never a float.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Money(i64);

impl Span {
    pub const ZERO: Span = Span(0);
    pub const fn from_millis(millis: i64) -> Span {
        Span(millis)
    }
    pub const fn from_secs(secs: i64) -> Span {
        Span(secs.saturating_mul(1_000))
    }
    pub const fn from_minutes(minutes: i64) -> Span {
        Span::from_secs(minutes.saturating_mul(60))
    }
    pub const fn from_hours(hours: i64) -> Span {
        Span::from_minutes(hours.saturating_mul(60))
    }
    pub const fn from_days(days: i64) -> Span {
        Span::from_hours(days.saturating_mul(24))
    }
    pub const fn millis(self) -> i64 {
        self.0
    }
    pub const fn secs(self) -> i64 {
        self.0 / 1_000
    }
    pub fn plus(self, other: Span) -> Span {
        Span(self.0.saturating_add(other.0))
    }
    pub fn minus(self, other: Span) -> Span {
        Span(self.0.saturating_sub(other.0))
    }
    pub fn times(self, factor: i64) -> Span {
        Span(self.0.saturating_mul(factor))
    }
    pub fn min(self, other: Span) -> Span {
        if self <= other { self } else { other }
    }
}

impl Time {
    pub const EPOCH: Time = Time(0);
    pub const fn from_millis(millis: i64) -> Time {
        Time(millis)
    }
    pub const fn millis(self) -> i64 {
        self.0
    }
    pub fn plus(self, span: Span) -> Time {
        Time(self.0.saturating_add(span.0))
    }
    pub fn minus(self, span: Span) -> Time {
        Time(self.0.saturating_sub(span.0))
    }
    /// How long after `earlier` this moment is (negative when it is before).
    pub fn since(self, earlier: Time) -> Span {
        Span(self.0.saturating_sub(earlier.0))
    }

    pub fn civil(self) -> Civil {
        let days = self.0.div_euclid(86_400_000);
        let rest = self.0.rem_euclid(86_400_000);
        let (year, month, day) = civil_from_days(days);
        Civil {
            year,
            month,
            day,
            hour: (rest / 3_600_000) as u32,
            minute: (rest / 60_000 % 60) as u32,
            second: (rest / 1_000 % 60) as u32,
            millis: (rest % 1_000) as u32,
        }
    }

    /// The moment a civil date and time (in UTC) names; `None` when it does not exist.
    pub(crate) fn from_civil(civil: Civil) -> Option<Time> {
        let valid = (1..=12).contains(&civil.month)
            && civil.day >= 1
            && civil.day <= days_in_month(civil.year, civil.month)
            && civil.hour < 24
            && civil.minute < 60
            && civil.second < 60
            && civil.millis < 1_000;
        if !valid {
            return None;
        }
        let days = days_from_civil(civil.year, civil.month, civil.day);
        let ms = i64::from(civil.hour) * 3_600_000
            + i64::from(civil.minute) * 60_000
            + i64::from(civil.second) * 1_000
            + i64::from(civil.millis);
        days.checked_mul(86_400_000)?.checked_add(ms).map(Time)
    }

    /// `2027-01-10T00:00:00Z`, with `.mmm` only when there are milliseconds.
    pub fn to_rfc3339(self) -> String {
        let c = self.civil();
        let fraction = if c.millis == 0 {
            String::new()
        } else {
            format!(".{:03}", c.millis)
        };
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{fraction}Z",
            c.year, c.month, c.day, c.hour, c.minute, c.second
        )
    }

    /// Parses RFC 3339 with `Z` or a numeric offset; sub-millisecond digits are dropped.
    pub fn parse_rfc3339(text: &str) -> Result<Time, TimeError> {
        let err = || TimeError(text.chars().take(40).collect());
        let b = text.as_bytes();
        let digits = |from: usize, len: usize| -> Option<i64> {
            let part = b.get(from..from + len)?;
            if part.iter().all(u8::is_ascii_digit) {
                std::str::from_utf8(part).ok()?.parse().ok()
            } else {
                None
            }
        };
        let sep = |at: usize, want: &[u8]| b.get(at).is_some_and(|c| want.contains(c));
        if !(sep(4, b"-") && sep(7, b"-") && sep(10, b"Tt") && sep(13, b":") && sep(16, b":")) {
            return Err(err());
        }
        let (year, month, day) = (digits(0, 4), digits(5, 2), digits(8, 2));
        let (hour, minute, second) = (digits(11, 2), digits(14, 2), digits(17, 2));
        let (Some(year), Some(month), Some(day)) = (year, month, day) else {
            return Err(err());
        };
        let (Some(hour), Some(minute), Some(second)) = (hour, minute, second) else {
            return Err(err());
        };
        let mut at = 19;
        let mut millis = 0_i64;
        if sep(at, b".") {
            let start = at + 1;
            let mut end = start;
            while b.get(end).is_some_and(u8::is_ascii_digit) {
                end += 1;
            }
            if end == start || end - start > 9 {
                return Err(err());
            }
            for (i, digit) in b[start..end].iter().take(3).enumerate() {
                millis += i64::from(digit - b'0') * [100, 10, 1][i];
            }
            at = end;
        }
        let offset_minutes = match b.get(at) {
            Some(b'Z' | b'z') if at + 1 == b.len() => 0,
            Some(sign @ (b'+' | b'-')) if at + 6 == b.len() && sep(at + 3, b":") => {
                let (Some(h), Some(m)) = (digits(at + 1, 2), digits(at + 4, 2)) else {
                    return Err(err());
                };
                if h > 23 || m > 59 {
                    return Err(err());
                }
                let total = h * 60 + m;
                if *sign == b'-' { -total } else { total }
            }
            _ => return Err(err()),
        };
        let civil = Civil {
            year,
            month: month as u32,
            day: day as u32,
            hour: hour as u32,
            minute: minute as u32,
            second: second as u32,
            millis: millis as u32,
        };
        let utc = Time::from_civil(civil).ok_or_else(err)?;
        Ok(utc.minus(Span::from_minutes(offset_minutes)))
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rfc3339())
    }
}

/// A text that is not an RFC 3339 time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeError(pub String);

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not an RFC 3339 time: {:?}", self.0)
    }
}

impl std::error::Error for TimeError {}

/// A calendar date and time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub millis: u32,
}

pub(crate) fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub(crate) fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day count since 1970-01-01.
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// Day of the week of a day count since 1970-01-01: 0 is Sunday.
pub(crate) fn weekday_of_days(days: i64) -> u32 {
    (days + 4).rem_euclid(7) as u32
}

impl Money {
    pub const ZERO: Money = Money(0);
    const MICROS: i64 = 1_000_000;

    pub const fn from_micros(micros: i64) -> Money {
        Money(micros)
    }
    pub const fn from_units(units: i64) -> Money {
        Money(units.saturating_mul(Self::MICROS))
    }
    pub const fn micros(self) -> i64 {
        self.0
    }
    pub fn plus(self, other: Money) -> Money {
        Money(self.0.saturating_add(other.0))
    }
    pub fn minus(self, other: Money) -> Money {
        Money(self.0.saturating_sub(other.0))
    }
    /// `percent` per cent of this amount, rounded down.
    pub fn percent(self, percent: u32) -> Money {
        let wide = i128::from(self.0) * i128::from(percent) / 100;
        Money(i64::try_from(wide).unwrap_or(i64::MAX))
    }
    pub fn max(self, other: Money) -> Money {
        if self >= other { self } else { other }
    }

    /// `12`, `3.5` or `0.000001`: at most six decimals.
    pub fn parse(text: &str) -> Result<Money, MoneyError> {
        let err = || MoneyError(text.chars().take(40).collect());
        let (negative, body) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (whole, fraction) = body.split_once('.').unwrap_or((body, ""));
        let plain = |s: &str| s.chars().all(|c| c.is_ascii_digit());
        if whole.is_empty() || !plain(whole) || !plain(fraction) || fraction.len() > 6 {
            return Err(err());
        }
        let units: i64 = whole.parse().map_err(|_| err())?;
        let mut micros: i64 = 0;
        for (i, digit) in fraction.bytes().enumerate() {
            micros += i64::from(digit - b'0') * 10_i64.pow(5 - i as u32);
        }
        let total = units
            .checked_mul(Self::MICROS)
            .and_then(|u| u.checked_add(micros))
            .ok_or_else(err)?;
        Ok(Money(if negative { -total } else { total }))
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let abs = self.0.unsigned_abs();
        let (whole, micros) = (abs / 1_000_000, abs % 1_000_000);
        if micros == 0 {
            write!(f, "{sign}{whole}")
        } else {
            let fraction = format!("{micros:06}");
            write!(f, "{sign}{whole}.{}", fraction.trim_end_matches('0'))
        }
    }
}

/// A text that is not an amount of money.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoneyError(pub String);

impl fmt::Display for MoneyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not an amount of money: {:?}", self.0)
    }
}

impl std::error::Error for MoneyError {}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn formats_known_instants() {
        assert_eq!(Time::EPOCH.to_rfc3339(), "1970-01-01T00:00:00Z");
        assert_eq!(
            Time::from_millis(1_798_675_200_123).to_rfc3339(),
            "2026-12-31T00:00:00.123Z"
        );
        assert_eq!(
            Time::from_millis(-1).to_rfc3339(),
            "1969-12-31T23:59:59.999Z"
        );
    }

    #[test]
    fn parses_offsets_and_fractions() {
        let utc = Time::parse_rfc3339("2027-01-10T00:00:00Z").unwrap();
        assert_eq!(Time::parse_rfc3339("2027-01-10T02:00:00+02:00"), Ok(utc));
        assert_eq!(Time::parse_rfc3339("2027-01-09T18:30:00-05:30"), Ok(utc));
        assert_eq!(
            Time::parse_rfc3339("2027-01-10T00:00:00.5Z")
                .unwrap()
                .since(utc),
            Span::from_millis(500)
        );
        assert_eq!(
            Time::parse_rfc3339("2027-01-10T00:00:00.123456789Z")
                .unwrap()
                .since(utc),
            Span::from_millis(123)
        );
    }

    #[test]
    fn refuses_impossible_or_malformed_times() {
        for text in [
            "",
            "2027-02-29T00:00:00Z",
            "2027-13-01T00:00:00Z",
            "2027-01-01T24:00:00Z",
            "2027-01-01T00:00:60Z",
            "2027-01-01 00:00:00Z",
            "2027-01-01T00:00:00",
            "2027-01-01T00:00:00+0200",
            "2027-01-01T00:00:00.Z",
            "2027-01-01T00:00:00Zjunk",
        ] {
            assert!(Time::parse_rfc3339(text).is_err(), "{text}");
        }
        assert!(Time::parse_rfc3339("2028-02-29T00:00:00Z").is_ok());
    }

    #[test]
    fn weekdays_are_right() {
        assert_eq!(weekday_of_days(0), 4);
        assert_eq!(weekday_of_days(days_from_civil(2026, 12, 21)), 1);
    }

    #[test]
    fn money_is_exact() {
        assert_eq!(Money::parse("3.5").unwrap(), Money::from_micros(3_500_000));
        assert_eq!(Money::parse("0.000001").unwrap().micros(), 1);
        assert_eq!(Money::from_micros(3_500_000).to_string(), "3.5");
        assert_eq!(Money::from_units(12).to_string(), "12");
        assert_eq!(Money::from_micros(-1_250_000).to_string(), "-1.25");
        assert!(Money::parse("1.0000001").is_err());
        assert!(Money::parse("1e3").is_err());
        assert!(Money::parse("").is_err());
        assert_eq!(Money::from_units(100).percent(20), Money::from_units(20));
    }

    #[test]
    fn arithmetic_saturates() {
        let late = Time::from_millis(i64::MAX);
        assert_eq!(late.plus(Span::from_secs(1)), late);
        assert_eq!(
            Span::from_millis(i64::MAX).times(2),
            Span::from_millis(i64::MAX)
        );
    }

    proptest! {
        #[test]
        fn rfc3339_round_trips(ms in -62_135_596_800_000_i64..253_402_300_799_000_i64) {
            let time = Time::from_millis(ms);
            prop_assert_eq!(Time::parse_rfc3339(&time.to_rfc3339()), Ok(time));
        }

        #[test]
        fn money_round_trips(micros in (i64::MIN + 1)..i64::MAX) {
            let money = Money::from_micros(micros);
            prop_assert_eq!(Money::parse(&money.to_string()), Ok(money));
        }

        #[test]
        fn civil_days_round_trip(days in -800_000_i64..800_000) {
            let (y, m, d) = civil_from_days(days);
            prop_assert_eq!(days_from_civil(y, m, d), days);
        }
    }
}
