//! A clock that moves only when the simulation says so.

use domain::time::{Span, Time};
use engine::Clock;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

/// Where the simulated days start: a fixed moment, so every run is the same.
pub const START: i64 = 1_800_000_000_000;

pub struct SimClock(AtomicI64);

impl SimClock {
    pub fn new() -> Arc<SimClock> {
        Arc::new(SimClock(AtomicI64::new(START)))
    }

    pub fn advance(&self, span: Span) {
        self.0.fetch_add(span.millis(), Ordering::SeqCst);
    }

    /// Jumps to a moment, forwards or backwards (a clock jump fault).
    pub fn set(&self, at: Time) {
        self.0.store(at.millis(), Ordering::SeqCst);
    }

    pub fn time(&self) -> Time {
        Time::from_millis(self.0.load(Ordering::SeqCst))
    }
}

impl Clock for SimClock {
    fn now(&self) -> Time {
        self.time()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_moves_only_when_told_and_can_jump_back() {
        let clock = SimClock::new();
        let start = clock.now();
        assert_eq!(clock.now(), start);
        clock.advance(Span::from_secs(5));
        assert_eq!(clock.now(), start.plus(Span::from_secs(5)));
        clock.set(start);
        assert_eq!(clock.now(), start);
    }
}
