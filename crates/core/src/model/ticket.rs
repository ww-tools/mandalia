//! Tickets: the unit of intent (spec 04 section 1).

use crate::command::CriterionResult;
use crate::model::attempt::Outcome;
use crate::output::{Criterion, Finding};
use crate::time::{Money, Time};
use crate::types::{CommitSha, Fingerprint, Priority, Profile, ProjectId, RunId, TicketId};
use serde::{Deserialize, Serialize};

/// Stored states. `blocked`, `ready` and `needs_human` are derived, never stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketState {
    Open,
    Active,
    Done,
    Cancelled,
    Parked,
}

impl TicketState {
    pub fn is_closed(self) -> bool {
        match self {
            TicketState::Done | TicketState::Cancelled => true,
            TicketState::Open | TicketState::Active | TicketState::Parked => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Assignee {
    Agent,
    Human,
}

/// A person's answer to a question ticket.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// Position in the question's options.
    pub choice: usize,
    pub note: String,
    pub at: Time,
    /// True when the recommended default applied at the deadline.
    pub by_default: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionData {
    pub options: Vec<String>,
    pub recommended: usize,
    pub deadline: Option<Time>,
    /// Only a reversible choice may be applied by default at the deadline.
    pub reversible: bool,
    /// The ticket that waits for the answer.
    pub asked_by: Option<TicketId>,
    pub answer: Option<Answer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketKind {
    Change,
    Task {
        artifact: String,
        /// A reviewer reads the result before it is published.
        review: bool,
    },
    Question(QuestionData),
    Todo,
}

/// The kind without its data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KindName {
    Change,
    Task,
    Question,
    Todo,
}

impl TicketKind {
    pub fn name(&self) -> KindName {
        match self {
            TicketKind::Change => KindName::Change,
            TicketKind::Task { .. } => KindName::Task,
            TicketKind::Question(_) => KindName::Question,
            TicketKind::Todo => KindName::Todo,
        }
    }
}

impl KindName {
    pub fn as_str(self) -> &'static str {
        match self {
            KindName::Change => "change",
            KindName::Task => "task",
            KindName::Question => "question",
            KindName::Todo => "todo",
        }
    }
}

/// Why a ticket is parked and what was tried, for the Needs-you queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParkInfo {
    pub why: String,
    pub tried: Vec<String>,
    /// What the troubleshooter asks, with its choices, when it was the one that parked it.
    pub question: Option<crate::output::Question>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket {
    pub id: TicketId,
    pub project: ProjectId,
    pub kind: TicketKind,
    pub title: String,
    pub body: String,
    pub criteria: Vec<Criterion>,
    pub priority: Priority,
    pub profile: Profile,
    pub deps: Vec<TicketId>,
    pub parent: Option<TicketId>,
    pub discovered_from: Option<TicketId>,
    pub fingerprint: Fingerprint,
    pub assignee: Assignee,
    pub path_hints: Vec<String>,
    pub state: TicketState,
    pub plain_summary: String,
    /// Environment-repair tickets rank above their priority peers.
    pub repair: bool,
    pub cost: Money,
    /// Attempts whose cost nobody said: while there is one, `cost` reads "at least".
    pub cost_unknown: u32,
    /// The cost when a person last restarted it: the ceiling counts from here.
    pub cost_at_restart: Money,
    pub run: Option<RunId>,
    pub merged_commit: Option<CommitSha>,
    pub artifacts: Vec<String>,
    pub park: Option<ParkInfo>,
    /// Set by a diagnosis: the profile the rest of the work runs at.
    pub plan_profile: Option<Profile>,
    /// Diagnosis steps run in the current stretch of work (a failed one is retried once).
    pub diagnoses: u8,
    /// The tickets a diagnosis split this one into: it is done when all of them are.
    pub children: Vec<TicketId>,
    /// What the next `implement` must fix: the findings of the last failed verify or review.
    pub rework: Vec<Finding>,
    /// The blocking findings of every review round, kept for the evaluation case.
    pub review_history: Vec<Finding>,
    /// The blocking findings of the last review, handed to the next one to check first.
    pub review_findings: Vec<Finding>,
    /// How each criterion stood after the last passing `verify`, for the reviewer.
    pub criteria_results: Vec<CriterionResult>,
    pub created: Time,
    pub closed: Option<Time>,
    work_failures: u32,
}

impl Ticket {
    /// The cost in words: "at least" when part of it was never said.
    pub(crate) fn spent(&self) -> String {
        match self.cost_unknown {
            0 => self.cost.to_string(),
            _ => format!("at least {}", self.cost),
        }
    }

    /// A new open ticket with every optional part empty.
    pub fn new(
        id: TicketId,
        project: ProjectId,
        kind: TicketKind,
        title: &str,
        created: Time,
    ) -> Ticket {
        let fingerprint = ticket_fingerprint(title, &project, kind.name());
        Ticket {
            id,
            project,
            kind,
            title: title.to_string(),
            body: String::new(),
            criteria: Vec::new(),
            priority: Priority::P2,
            profile: Profile::Standard,
            deps: Vec::new(),
            parent: None,
            discovered_from: None,
            fingerprint,
            assignee: Assignee::Agent,
            path_hints: Vec::new(),
            state: TicketState::Open,
            plain_summary: String::new(),
            repair: false,
            cost: Money::ZERO,
            cost_unknown: 0,
            cost_at_restart: Money::ZERO,
            run: None,
            merged_commit: None,
            artifacts: Vec::new(),
            park: None,
            plan_profile: None,
            diagnoses: 0,
            children: Vec::new(),
            rework: Vec::new(),
            review_history: Vec::new(),
            review_findings: Vec::new(),
            criteria_results: Vec::new(),
            created,
            closed: None,
            work_failures: 0,
        }
    }

    pub fn work_failures(&self) -> u32 {
        self.work_failures
    }

    /// The only way a failure is counted: only a `work` outcome increments (L6, invariant 3).
    /// Returns whether it counted.
    pub(crate) fn record_outcome(&mut self, outcome: &Outcome) -> bool {
        if outcome.counts_as_work_failure() {
            self.work_failures = self.work_failures.saturating_add(1);
            true
        } else {
            false
        }
    }

    /// A diagnosis found the environment at fault: the failures so far are reclassified.
    pub(crate) fn reset_work_failures(&mut self) {
        self.work_failures = 0;
    }

    /// Derived: a question or todo, or a parked ticket, waits for a person.
    pub fn needs_human(&self) -> bool {
        match self.kind {
            TicketKind::Question(_) | TicketKind::Todo => !self.state.is_closed(),
            TicketKind::Change | TicketKind::Task { .. } => self.state == TicketState::Parked,
        }
    }
}

fn words(text: &str) -> String {
    let lowered: String = text
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect();
    lowered.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Fingerprint of a ticket: normalised title, project and kind. Two tickets with the
/// same fingerprint are near-duplicates.
pub(crate) fn ticket_fingerprint(title: &str, project: &ProjectId, kind: KindName) -> Fingerprint {
    let text = format!("{}\n{}\n{}", words(title), project, kind.as_str());
    Fingerprint::of(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::attempt::{EnvDetail, WorkDetail};

    fn ticket() -> Ticket {
        Ticket::new(
            TicketId::parse("APP-1").unwrap(),
            ProjectId::parse("app").unwrap(),
            TicketKind::Change,
            "Fix the thing",
            Time::EPOCH,
        )
    }

    #[test]
    // enforces: L6
    fn r07_environment_outcomes_never_count_as_work_failures() {
        let mut t = ticket();
        for _ in 0..3 {
            assert!(!t.record_outcome(&Outcome::Environment(EnvDetail::RunnerLost)));
        }
        assert!(t.record_outcome(&Outcome::Work(WorkDetail::GateFailed)));
        assert_eq!(t.work_failures(), 1);
        assert_eq!(t.profile, Profile::Standard);
        assert!(!t.record_outcome(&Outcome::Budget));
        assert!(!t.record_outcome(&Outcome::Conflict));
        assert!(!t.record_outcome(&Outcome::Ok));
        t.reset_work_failures();
        assert_eq!(t.work_failures(), 0);
    }

    #[test]
    fn fingerprints_ignore_case_and_punctuation_only() {
        let p = ProjectId::parse("app").unwrap();
        let a = ticket_fingerprint("Fix the  thing!", &p, KindName::Change);
        assert_eq!(a, ticket_fingerprint("fix THE thing", &p, KindName::Change));
        assert_ne!(a, ticket_fingerprint("fix the thing", &p, KindName::Task));
        assert_ne!(
            a,
            ticket_fingerprint("fix the other thing", &p, KindName::Change)
        );
        assert_ne!(
            a,
            ticket_fingerprint(
                "fix the thing",
                &ProjectId::parse("b").unwrap(),
                KindName::Change
            )
        );
    }

    #[test]
    fn needs_human_is_derived() {
        let mut t = ticket();
        assert!(!t.needs_human());
        t.state = TicketState::Parked;
        assert!(t.needs_human());
        let mut q = ticket();
        q.kind = TicketKind::Todo;
        assert!(q.needs_human());
        q.state = TicketState::Done;
        assert!(!q.needs_human());
    }

    #[test]
    fn a_ticket_round_trips() {
        let mut t = ticket();
        t.criteria.push(Criterion::Command {
            run: "x".into(),
            says: "y".into(),
        });
        t.kind = TicketKind::Question(QuestionData {
            options: vec!["a".into(), "b".into()],
            recommended: 0,
            deadline: Some(Time::from_millis(5)),
            reversible: true,
            asked_by: Some(TicketId::parse("APP-2").unwrap()),
            answer: None,
        });
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Ticket>(&json).unwrap(), t);
    }
}
