//! Time as the engine sees it: a trait with the real clock here, and the fake one in the
//! simulation kit. The engine reads the clock and passes the time into the domain; the domain
//! never reads it (ADR 0001).

use domain::time::Time;
use std::time::{SystemTime, UNIX_EPOCH};

pub trait Clock: Send + Sync {
    fn now(&self) -> Time;
}

/// The computer's clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Time {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => Time::from_millis(i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
            Err(_) => Time::EPOCH,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_real_clock_is_after_the_year_2020() {
        // 2020-01-01 in milliseconds.
        assert!(SystemClock.now().millis() > 1_577_836_800_000);
    }
}
