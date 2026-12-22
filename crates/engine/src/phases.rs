//! The phases of one tick (spec 04 section 13), each behind its own failure boundary (L4).

use domain::time::Time;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Phase 1: the tick is counted and its time is taken.
    Ingest,
    /// Phase 2: leases, timeouts and waits past their deadline.
    Expire,
    /// Phase 3: decide what follows each finished step.
    Advance,
    /// Phase 4: order the ready work, record each hold, check the stall rule.
    Schedule,
    /// Phase 5: schedules fire and services are brought to their desired state.
    Services,
    /// Phase 6: apply recorded results of effects, and wake the executor.
    Outbox,
    /// Phase 7: workspaces nobody wants.
    Garbage,
    /// Phase 8: every invariant of one state.
    Invariants,
    /// After phase 9: pruning, backups and old request keys.
    Housekeeping,
}

impl Phase {
    pub const ALL: [Phase; 9] = [
        Phase::Ingest,
        Phase::Expire,
        Phase::Advance,
        Phase::Schedule,
        Phase::Services,
        Phase::Outbox,
        Phase::Garbage,
        Phase::Invariants,
        Phase::Housekeeping,
    ];

    /// A stable word, used in fingerprints and logs.
    pub fn name(self) -> &'static str {
        match self {
            Phase::Ingest => "ingest",
            Phase::Expire => "expire",
            Phase::Advance => "advance",
            Phase::Schedule => "schedule",
            Phase::Services => "services",
            Phase::Outbox => "outbox",
            Phase::Garbage => "garbage",
            Phase::Invariants => "invariants",
            Phase::Housekeeping => "housekeeping",
        }
    }

    /// What the step does, in words a beginner knows.
    pub fn plain(self) -> &'static str {
        match self {
            Phase::Ingest => "starting the regular check",
            Phase::Expire => "ending work that ran out of time",
            Phase::Advance => "moving finished work on to what comes next",
            Phase::Schedule => "choosing what to start next",
            Phase::Services => "keeping services and timed jobs on schedule",
            Phase::Outbox => "passing on results of actions taken outside",
            Phase::Garbage => "clearing away leftover work folders",
            Phase::Invariants => "checking that everything is consistent",
            Phase::Housekeeping => "tidying old records and making backups",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PhaseOutcome {
    Ok,
    /// The phase failed; the reason is for logs. One incident was recorded.
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PhaseReport {
    pub phase: Phase,
    pub outcome: PhaseOutcome,
    pub took: Duration,
}

/// What one tick did, phase by phase, with how long each took (phase 9 of the spec).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TickReport {
    pub tick: u64,
    pub at: Time,
    pub phases: Vec<PhaseReport>,
}

impl TickReport {
    pub fn failed(&self) -> Vec<Phase> {
        self.phases
            .iter()
            .filter(|p| matches!(p.outcome, PhaseOutcome::Failed(_)))
            .map(|p| p.phase)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique_and_plain() {
        let mut seen = std::collections::BTreeSet::new();
        for p in Phase::ALL {
            assert!(seen.insert(p.name()));
            for banned in ["tick", "phase", "outbox", "effect", "invariant"] {
                assert!(!p.plain().contains(banned), "{}", p.plain());
            }
        }
    }
}
