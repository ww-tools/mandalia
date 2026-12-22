//! The flake registry, the finding-class registry and evaluation cases
//! (spec 04 sections 4 and 7).

use crate::output::{Criterion, Finding, FindingKind};
use crate::time::{Span, Time};
use crate::types::{CommitSha, Fingerprint, ProjectId, TestName, TicketId, TreeHash};
use serde::{Deserialize, Serialize};

/// Sightings of one test failing intermittently on the base.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flake {
    pub project: ProjectId,
    pub test: TestName,
    pub sightings: Vec<Time>,
    /// The ticket filed for it (once per test).
    pub ticket: Option<TicketId>,
    pub quarantined: bool,
}

impl Flake {
    pub fn new(project: ProjectId, test: TestName) -> Flake {
        Flake {
            project,
            test,
            sightings: Vec::new(),
            ticket: None,
            quarantined: false,
        }
    }

    pub(crate) fn sightings_within(&self, now: Time, window: Span) -> usize {
        let from = now.minus(window);
        self.sightings
            .iter()
            .filter(|t| **t > from && **t <= now)
            .count()
    }

    /// True when a ticket should be filed now: enough sightings in the window and none filed yet.
    pub(crate) fn should_file(&self, now: Time, window: Span, threshold: u32) -> bool {
        self.ticket.is_none() && self.sightings_within(now, window) >= threshold as usize
    }
}

/// A class of blocking finding, counted per project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindingClass {
    pub project: ProjectId,
    pub class: Fingerprint,
    pub kind: FindingKind,
    pub sightings: Vec<Time>,
    /// The tree of the first sighting: the new check must fail on it.
    pub first_tree: TreeHash,
    /// The "Add a check for <class>" ticket, filed once per class.
    pub ticket: Option<TicketId>,
    /// Set when that ticket closes: the reviewer is told not to report it.
    pub decided_by_tool: bool,
}

impl FindingClass {
    pub fn new(
        project: ProjectId,
        class: Fingerprint,
        kind: FindingKind,
        first_tree: TreeHash,
    ) -> FindingClass {
        FindingClass {
            project,
            class,
            kind,
            sightings: Vec::new(),
            first_tree,
            ticket: None,
            decided_by_tool: false,
        }
    }

    /// True on the second sighting within the window, when no ticket was filed yet.
    pub(crate) fn should_file(&self, now: Time, window: Span) -> bool {
        let from = now.minus(window);
        let recent = self
            .sightings
            .iter()
            .filter(|t| **t > from && **t <= now)
            .count();
        self.ticket.is_none() && recent >= 2
    }
}

/// A finding's class: its kind plus a normalised description of the defect shape. Digits,
/// quoted text and paths are dropped so two sightings of one shape agree.
pub(crate) fn finding_class(finding: &Finding) -> Fingerprint {
    let mut shape = String::new();
    let mut quote: Option<char> = None;
    for c in finding.claim.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '`' || c == '"' || c == '\'' => quote = Some(c),
            None if c.is_ascii_digit() => {}
            None if c.is_alphabetic() => shape.push(c.to_ascii_lowercase()),
            None => shape.push(' '),
        }
    }
    let words: Vec<&str> = shape
        .split_whitespace()
        .filter(|w| !w.contains('/'))
        .collect();
    let text = format!("{:?}\n{}", finding.kind, words.join(" "));
    Fingerprint::of(text.as_bytes())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvalOutcome {
    FailedReviewThenPassed,
    Parked,
}

/// A change that failed review and later passed, or a parked ticket: input to the
/// evaluation harness.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalCase {
    pub ticket: TicketId,
    pub project: ProjectId,
    pub base: Option<CommitSha>,
    pub title: String,
    pub body: String,
    pub criteria: Vec<Criterion>,
    pub findings: Vec<Finding>,
    pub outcome: EvalOutcome,
    pub at: Time,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(claim: &str) -> Finding {
        Finding {
            kind: FindingKind::Defect,
            blocking: true,
            file: None,
            line: None,
            claim: claim.into(),
            evidence: "e".into(),
        }
    }

    #[test]
    fn a_flake_files_one_ticket_at_three_sightings_in_seven_days() {
        let day = Span::from_days(1);
        let mut f = Flake::new(
            ProjectId::parse("app").unwrap(),
            TestName::parse("t::a").unwrap(),
        );
        let now = Time::EPOCH.plus(Span::from_days(30));
        f.sightings = vec![now.minus(day.times(6)), now.minus(day), now];
        assert!(f.should_file(now, Span::from_days(7), 3));
        f.sightings[0] = now.minus(day.times(8));
        assert!(!f.should_file(now, Span::from_days(7), 3));
        f.sightings[0] = now.minus(day.times(6));
        f.ticket = Some(TicketId::parse("APP-9").unwrap());
        assert!(!f.should_file(now, Span::from_days(7), 3));
    }

    #[test]
    fn the_second_sighting_within_thirty_days_files_once() {
        let mut c = FindingClass::new(
            ProjectId::parse("app").unwrap(),
            finding_class(&finding("x")),
            FindingKind::Defect,
            TreeHash::parse(&"a".repeat(40)).unwrap(),
        );
        let now = Time::EPOCH.plus(Span::from_days(100));
        c.sightings = vec![now.minus(Span::from_days(29))];
        assert!(!c.should_file(now, Span::from_days(30)));
        c.sightings.push(now);
        assert!(c.should_file(now, Span::from_days(30)));
        c.ticket = Some(TicketId::parse("APP-1").unwrap());
        assert!(!c.should_file(now, Span::from_days(30)));
        c.ticket = None;
        c.sightings = vec![now.minus(Span::from_days(31)), now];
        assert!(!c.should_file(now, Span::from_days(30)));
    }

    #[test]
    fn a_class_ignores_numbers_quotes_and_case() {
        let a = finding_class(&finding("Unchecked `foo` call at line 12"));
        let b = finding_class(&finding("unchecked 'bar' call at line 99"));
        assert_eq!(a, b);
        assert_ne!(
            a,
            finding_class(&finding("Missing timeout on adapter call"))
        );
        let mut other_kind = finding("Unchecked call at line 1");
        other_kind.kind = FindingKind::Scope;
        assert_ne!(
            finding_class(&finding("Unchecked call at line 1")),
            finding_class(&other_kind)
        );
    }

    #[test]
    fn registries_round_trip() {
        let case = EvalCase {
            ticket: TicketId::parse("APP-1").unwrap(),
            project: ProjectId::parse("app").unwrap(),
            base: None,
            title: "t".into(),
            body: "b".into(),
            criteria: vec![Criterion::Judgement { text: "j".into() }],
            findings: vec![finding("x")],
            outcome: EvalOutcome::Parked,
            at: Time::EPOCH,
        };
        assert_eq!(
            serde_json::from_str::<EvalCase>(&serde_json::to_string(&case).unwrap()).unwrap(),
            case
        );
    }
}
