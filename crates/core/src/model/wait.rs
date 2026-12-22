//! Waits (L3: every wait ends). A wait is built by one constructor that takes a
//! deadline and a timeout action, and its fields are private.
//!
//! ```compile_fail
//! use domain::model::wait::{OnTimeout, Wait, WaitSubject};
//! use domain::types::{TicketId, WaitId};
//! // No deadline: there is no constructor that allows it.
//! let _ = Wait::new(
//!     WaitId::new(1),
//!     WaitSubject::Ticket(TicketId::parse("APP-1").unwrap()),
//!     "waiting".to_string(),
//!     OnTimeout::Park,
//! );
//! ```
//!
//! ```compile_fail
//! use domain::model::wait::{OnTimeout, Wait, WaitSubject};
//! use domain::time::Time;
//! use domain::types::{TicketId, WaitId};
//! // The fields are private: a struct literal does not compile.
//! let _ = Wait {
//!     id: WaitId::new(1),
//!     subject: WaitSubject::Ticket(TicketId::parse("APP-1").unwrap()),
//!     reason: "x".to_string(),
//!     deadline: Time::EPOCH,
//!     on_timeout: OnTimeout::Park,
//! };
//! ```

//! The same call with a deadline and a timeout action compiles, so the failures above
//! are about the missing pieces and not about a wrong path:
//!
//! ```
//! use domain::model::wait::{OnTimeout, Wait, WaitSubject};
//! use domain::time::Time;
//! use domain::types::{TicketId, WaitId};
//! let wait = Wait::new(
//!     WaitId::new(1),
//!     WaitSubject::Ticket(TicketId::parse("APP-1").unwrap()),
//!     "waiting".to_string(),
//!     Time::EPOCH,
//!     OnTimeout::Park,
//! );
//! assert_eq!(wait.on_timeout(), OnTimeout::Park);
//! ```
//!
use crate::command::ProbeSubject;
use crate::time::Time;
use crate::types::{AccountId, ProjectId, StepId, TicketId, WaitId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitSubject {
    Step(StepId),
    Ticket(TicketId),
    Question(TicketId),
    Approval(StepId),
    Account(AccountId),
    Project(ProjectId),
    /// A refused sign-in: the hold ends when a probe passes.
    Credential(ProbeSubject),
}

/// What happens when the deadline passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnTimeout {
    Requeue,
    ApplyDefault,
    Park,
    Fail,
    Reprobe,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wait {
    id: WaitId,
    subject: WaitSubject,
    reason: String,
    deadline: Time,
    on_timeout: OnTimeout,
}

impl Wait {
    /// The only way to make a wait: all of it, including when it ends and what then.
    pub fn new(
        id: WaitId,
        subject: WaitSubject,
        reason: String,
        deadline: Time,
        on_timeout: OnTimeout,
    ) -> Wait {
        Wait {
            id,
            subject,
            reason,
            deadline,
            on_timeout,
        }
    }
    pub fn id(&self) -> WaitId {
        self.id
    }
    pub fn subject(&self) -> &WaitSubject {
        &self.subject
    }
    pub fn reason(&self) -> &str {
        &self.reason
    }
    pub fn deadline(&self) -> Time {
        self.deadline
    }
    pub fn on_timeout(&self) -> OnTimeout {
        self.on_timeout
    }
    pub fn is_due(&self, now: Time) -> bool {
        self.deadline <= now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l03_a_wait_carries_deadline_and_timeout_action() {
        let wait = Wait::new(
            WaitId::new(3),
            WaitSubject::Account(AccountId::parse("main").unwrap()),
            "credential rejected".into(),
            Time::from_millis(10),
            OnTimeout::Reprobe,
        );
        assert!(!wait.is_due(Time::from_millis(9)));
        assert!(wait.is_due(Time::from_millis(10)));
        assert_eq!(wait.on_timeout(), OnTimeout::Reprobe);
        let json = serde_json::to_string(&wait).unwrap();
        assert_eq!(serde_json::from_str::<Wait>(&json).unwrap(), wait);
    }

    #[test]
    // enforces: INV4
    fn l03_a_stored_wait_without_a_deadline_is_refused() {
        let json = r#"{"id":"w-1","subject":{"ticket":"APP-1"},"reason":"x","on_timeout":"park"}"#;
        assert!(serde_json::from_str::<Wait>(json).is_err());
        let json = r#"{"id":"w-1","subject":{"ticket":"APP-1"},"reason":"x","deadline":5}"#;
        assert!(serde_json::from_str::<Wait>(json).is_err());
    }
}
