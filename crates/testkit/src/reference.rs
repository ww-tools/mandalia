//! The reference model of the work engine (spec 09 section 2.7): an in-memory state machine
//! with no persistence, no leases, no capacity, no time and no concurrency, small enough to
//! read in one sitting. It knows one thing: how a `change` ticket moves through the built-in
//! pipeline (spec 04 section 2) when each step ends in a given way. The model-based test
//! drives the real engine and this model with the same random sequence and asserts they agree
//! on every ticket's observable state, and that the engine offers each ticket exactly the
//! step the model expects next.
//!
//! The model covers a ticket's first two work failures (rework at the same profile, then one
//! raised profile). The third failure starts diagnosis, which is the domain's own tested
//! ground and not what this model is for.

use crate::runner::StepKind;
use std::collections::BTreeMap;

/// How one step of a ticket ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The step succeeds.
    Good,
    /// The work is at fault: the step fails and counts against the ticket.
    WorkFailure,
    /// The environment is at fault: the step is tried again, nothing counts.
    Environment,
    /// The merge candidate does not apply on the moved main: back to `implement`, nothing counts.
    Conflict,
}

/// What a person can see of a ticket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Open or active: the work is not over.
    Live,
    Done,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub seen: Seen,
    /// The step the pipeline offers next.
    pub next: StepKind,
    pub work_failures: u32,
    /// Environment failures so far, which the driver keeps small.
    pub environment_failures: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Model {
    tickets: BTreeMap<String, Ticket>,
}

impl Model {
    pub fn new() -> Model {
        Model::default()
    }

    pub fn create(&mut self, id: &str) {
        self.tickets.insert(
            id.to_string(),
            Ticket {
                seen: Seen::Live,
                next: StepKind::Implement,
                work_failures: 0,
                environment_failures: 0,
            },
        );
    }

    pub fn get(&self, id: &str) -> Option<&Ticket> {
        self.tickets.get(id)
    }

    pub fn ids(&self) -> Vec<String> {
        self.tickets.keys().cloned().collect()
    }

    /// A cancel is accepted for a ticket that is not over.
    pub fn cancel(&mut self, id: &str) -> bool {
        match self.tickets.get_mut(id) {
            Some(t) if t.seen == Seen::Live => {
                t.seen = Seen::Cancelled;
                true
            }
            Some(_) | None => false,
        }
    }

    /// What happens to a ticket when its next step ends as stated.
    pub fn end(&mut self, id: &str, ending: Ending) {
        let Some(t) = self.tickets.get_mut(id) else {
            return;
        };
        if t.seen != Seen::Live {
            return;
        }
        match ending {
            Ending::Good => {
                t.next = match t.next {
                    StepKind::Implement => StepKind::Verify,
                    StepKind::Verify => StepKind::Review,
                    StepKind::Review => StepKind::Merge,
                    StepKind::Merge => {
                        t.seen = Seen::Done;
                        StepKind::Merge
                    }
                    StepKind::Diagnose
                    | StepKind::Perform
                    | StepKind::Intake
                    | StepKind::Onboard
                    | StepKind::Command
                    | StepKind::Probe => t.next,
                };
            }
            Ending::WorkFailure => {
                t.work_failures += 1;
                t.next = StepKind::Implement;
            }
            Ending::Environment => t.environment_failures += 1,
            Ending::Conflict => t.next = StepKind::Implement,
        }
    }

    /// True when every ticket is over.
    pub fn finished(&self) -> bool {
        self.tickets.values().all(|t| t.seen != Seen::Live)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_walks_the_pipeline_and_fails_back_to_implement() {
        let mut m = Model::new();
        m.create("A-1");
        assert_eq!(m.get("A-1").unwrap().next, StepKind::Implement);
        m.end("A-1", Ending::Good);
        m.end("A-1", Ending::Good);
        assert_eq!(m.get("A-1").unwrap().next, StepKind::Review);
        m.end("A-1", Ending::WorkFailure);
        let t = m.get("A-1").unwrap();
        assert_eq!((t.next, t.work_failures), (StepKind::Implement, 1));
        m.end("A-1", Ending::Environment);
        assert_eq!(m.get("A-1").unwrap().work_failures, 1);
        for _ in 0..4 {
            m.end("A-1", Ending::Good);
        }
        assert_eq!(m.get("A-1").unwrap().seen, Seen::Done);
        assert!(m.finished());
        assert!(!m.cancel("A-1"), "a finished ticket cannot be cancelled");
    }

    #[test]
    fn a_conflict_costs_nothing_and_a_cancel_ends_the_ticket() {
        let mut m = Model::new();
        m.create("A-1");
        for _ in 0..3 {
            m.end("A-1", Ending::Good);
        }
        m.end("A-1", Ending::Conflict);
        let t = m.get("A-1").unwrap();
        assert_eq!((t.next, t.work_failures), (StepKind::Implement, 0));
        assert!(m.cancel("A-1"));
        m.end("A-1", Ending::Good);
        assert_eq!(m.get("A-1").unwrap().seen, Seen::Cancelled);
    }
}
