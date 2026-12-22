//! The flake registry, the finding-class registry and evaluation cases
//! (spec 04 sections 4 and 7).

use crate::output::{Criterion, Finding, FindingKind};
use crate::time::{Span, Time};
use crate::types::{CommitSha, Fingerprint, ProjectId, TestName, TicketId};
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
    /// The name the reviewer gave it, when it gave one.
    pub slug: Option<String>,
    /// The words of the first sighting.
    pub claim: String,
    /// The commit of the first sighting: the new check must fail on it.
    pub first_commit: CommitSha,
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
        first: &Finding,
        first_commit: CommitSha,
    ) -> FindingClass {
        FindingClass {
            project,
            class,
            kind,
            sightings: Vec::new(),
            slug: first.class.clone(),
            claim: first.claim.clone(),
            first_commit,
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

/// A finding's class: its kind plus the name the reviewer gave it, or without one its claim
/// in a normal form.
pub(crate) fn finding_class(finding: &Finding) -> Fingerprint {
    let shape = match &finding.class {
        Some(slug) => format!("name {slug}"),
        None => normalised(&finding.claim),
    };
    Fingerprint::of(format!("{:?}\n{shape}", finding.kind).as_bytes())
}

/// The words of a claim without digits, quoted text and paths, so that two sightings of one
/// shape agree. An apostrophe inside a word opens no quote, and nor does a mark that has no
/// partner.
fn normalised(claim: &str) -> String {
    let chars: Vec<char> = claim.chars().collect();
    let in_word = |i: usize| chars.get(i).is_some_and(|c| c.is_alphanumeric());
    let closes = |from: usize, q: char| {
        (from..chars.len()).find(|&i| chars.get(i) == Some(&q) && !(q == '\'' && in_word(i + 1)))
    };
    let mut plain = String::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        let opens =
            matches!(c, '`' | '"') || (c == '\'' && !at.checked_sub(1).is_some_and(in_word));
        match opens.then(|| closes(at + 1, c)).flatten() {
            Some(end) => {
                plain.push(' ');
                at = end;
            }
            None if c == '\'' => {}
            None => plain.push(c),
        }
        at += 1;
    }
    let words: Vec<String> = plain
        .split_whitespace()
        .filter(|w| !w.contains(['/', '\\']))
        .flat_map(|w| {
            w.split(|c: char| !c.is_alphabetic())
                .filter(|part| !part.is_empty())
                .map(str::to_ascii_lowercase)
        })
        .collect();
    if words.is_empty() {
        // Nothing but names and numbers: they are all there is to tell two claims apart.
        return format!("claim {claim}");
    }
    words.join(" ")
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
            class: None,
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
            &finding("x"),
            CommitSha::zero(),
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
    fn l24_an_apostrophe_and_a_path_do_not_make_or_break_a_class() {
        let class = |claim: &str| finding_class(&finding(claim));
        assert_ne!(class("It doesn't close"), class("It doesn't retry"));
        assert_eq!(
            class("src/a.rs leaks a handle"),
            class("lib/b.rs leaks a handle")
        );
        assert_ne!(class("a ` alone, then one"), class("a ` alone, then two"));
        let mut named = finding("one wording");
        named.class = Some("leak".into());
        let mut other = finding("another wording");
        other.class = Some("leak".into());
        assert_eq!(finding_class(&named), finding_class(&other));
    }

    #[test]
    fn l24_claims_made_only_of_names_and_numbers_stay_apart() {
        let class = |claim: &str| finding_class(&finding(claim));
        assert_ne!(class("`open()`: 1"), class("`close()`: 2"));
        assert_ne!(class("src/a.rs:3"), class("src/b.rs:9"));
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
