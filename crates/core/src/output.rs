//! What each role must return (spec 12): the six result types and the rules a
//! result must keep. There is one set of them. The `agents` crate reads text into
//! these types, and the kernel runs the same rules on every report, because a
//! runner is not trusted to have checked (G3). An unknown field is refused.

use crate::types::{CommitSha, GateStage, Profile, Role};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// One "done when" line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Criterion {
    /// A command that must exit 0 in the project's container.
    Command { run: String, says: String },
    /// A test selector that must exist, fail on the base and pass on the head.
    Test {
        selector: String,
        says: String,
        /// The commit the test must fail on, with the change's own test files laid
        /// over it, where that is not the base.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fails_on: Option<CommitSha>,
    },
    /// A named file or screenshot the change must produce.
    Artifact { name: String, shows: String },
    /// Prose the reviewer assesses against the diff.
    Judgement { text: String },
}

impl Criterion {
    /// The commit a test must fail on, where one is set. The factory sets it, never an agent.
    pub fn fails_on(&self) -> Option<&CommitSha> {
        match self {
            Criterion::Test { fails_on, .. } => fails_on.as_ref(),
            Criterion::Command { .. }
            | Criterion::Artifact { .. }
            | Criterion::Judgement { .. } => None,
        }
    }

    /// True when the kernel can decide it without a model.
    pub(crate) fn machine_checked(&self) -> bool {
        match self {
            Criterion::Command { .. } | Criterion::Test { .. } => true,
            Criterion::Artifact { .. } | Criterion::Judgement { .. } => false,
        }
    }

    fn check(&self, at: &str, out: &mut Vec<String>) {
        match self {
            Criterion::Command { run, says } => {
                filled(run, &format!("{at}.run"), out);
                plain(says, &format!("{at}.says"), out);
            }
            Criterion::Test { selector, says, .. } => {
                filled(selector, &format!("{at}.selector"), out);
                plain(says, &format!("{at}.says"), out);
            }
            Criterion::Artifact { name, shows } => {
                file_name(name, &format!("{at}.name"), out);
                plain(shows, &format!("{at}.shows"), out);
            }
            Criterion::Judgement { text } => plain(text, &format!("{at}.text"), out),
        }
    }
}

/// A decision for a person: always choices, always a recommendation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub text: String,
    pub options: Vec<String>,
    /// Position in `options` of the recommended one.
    pub recommended: usize,
    /// Only a reversible choice may fall back to its default at a deadline.
    pub reversible: bool,
    /// What choosing each option does, in the order of `options`. May be empty.
    #[serde(default)]
    pub effects: Vec<String>,
}

impl Question {
    fn check(&self, at: &str, out: &mut Vec<String>) {
        plain(&self.text, &format!("{at}.text"), out);
        if self.options.len() < 2 {
            out.push(format!(
                "{at}.options: a question needs at least two options"
            ));
        }
        let mut seen = BTreeSet::new();
        for (i, option) in self.options.iter().enumerate() {
            plain(option, &format!("{at}.options[{i}]"), out);
            if !seen.insert(option) {
                out.push(format!("{at}.options[{i}]: the same option twice"));
            }
        }
        if self.recommended >= self.options.len() {
            out.push(format!("{at}.recommended: not one of the options"));
        }
        if !self.effects.is_empty() && self.effects.len() != self.options.len() {
            out.push(format!("{at}.effects: one for each option, or none"));
        }
        for (i, effect) in self.effects.iter().enumerate() {
            plain(effect, &format!("{at}.effects[{i}]"), out);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkKind {
    Change,
    Task,
}

/// Other work an agent found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Discovered {
    pub kind: WorkKind,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub claim: String,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub output: String,
}

/// A request as the planner or the troubleshooter drafts it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftRequest {
    pub title: String,
    pub plain_summary: String,
    pub body: String,
    pub criteria: Vec<Criterion>,
    /// The roles call it `effort`.
    #[serde(rename = "effort")]
    pub profile: Profile,
    /// Positions of earlier requests in the same draft this one waits for.
    #[serde(default)]
    pub after: Vec<usize>,
}

/// The builder's or task worker's own claim; `verify` decides whether it is true.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentClaim {
    Done,
    Blocked,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum IntakeOutput {
    Draft { requests: Vec<DraftRequest> },
    Ask { questions: Vec<Question> },
}

/// Which of the three checks every project is asked about a proposed one is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    Tests,
    Lint,
    Types,
    #[default]
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedCheck {
    pub id: String,
    /// `fast` or `full`: the merge stage is not proposed.
    pub stage: GateStage,
    pub run: String,
    pub what: String,
    #[serde(default)]
    pub kind: CheckKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnboardOutput {
    pub image: String,
    #[serde(default)]
    pub setup: Vec<String>,
    pub checks: Vec<ProposedCheck>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImplementOutput {
    /// The roles call it `outcome`.
    #[serde(rename = "outcome")]
    pub claim: AgentClaim,
    pub summary: String,
    #[serde(default)]
    pub plain_summary: String,
    #[serde(default)]
    pub evidence: Vec<Evidence>,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub discovered: Vec<Discovered>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    Defect,
    MissingTest,
    CriterionUnmet,
    EvidenceMissing,
    Scope,
    Note,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub kind: FindingKind,
    pub blocking: bool,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    pub claim: String,
    #[serde(default)]
    pub evidence: String,
    /// A short name for the kind of defect, such as `unchecked-input`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
}

impl Finding {
    /// A blocking finding only blocks if it comes with proof: a file with a line, or a
    /// command (a line starting with `$ `) with what it printed.
    pub fn blocks(&self) -> bool {
        let at_a_line = self.file.is_some() && self.line.is_some();
        let mut run = self
            .evidence
            .lines()
            .map(str::trim)
            .skip_while(|l| !l.starts_with("$ "));
        let ran = run.next().is_some() && run.any(|l| !l.is_empty());
        self.blocking && !self.evidence.trim().is_empty() && (at_a_line || ran)
    }
    /// Marked blocking but without proof: it counts as a note and is recorded.
    pub(crate) fn is_downgraded(&self) -> bool {
        self.blocking && !self.blocks()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewOutput {
    pub findings: Vec<Finding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum DiagnoseOutput {
    Rewrite {
        why: String,
        body: String,
        criteria: Vec<Criterion>,
        /// The effort of the work that follows, when the troubleshooter names one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<Profile>,
    },
    Split {
        why: String,
        children: Vec<DraftRequest>,
    },
    Environment {
        what: String,
    },
    Cancel {
        why: String,
    },
    Park {
        why: String,
        question: Question,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerformOutput {
    /// The roles call it `outcome`.
    #[serde(rename = "outcome")]
    pub claim: AgentClaim,
    pub summary: String,
    #[serde(default)]
    pub plain_summary: String,
    #[serde(default)]
    pub artifacts: Vec<String>,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub discovered: Vec<Discovered>,
}

/// A parsed, accepted agent result, tagged with the role that produced it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "role", content = "result", rename_all = "snake_case")]
pub enum AgentOutput {
    Intake(IntakeOutput),
    Onboard(OnboardOutput),
    Implement(ImplementOutput),
    Review(ReviewOutput),
    Diagnose(DiagnoseOutput),
    Perform(PerformOutput),
}

impl AgentOutput {
    pub fn role(&self) -> Role {
        match self {
            AgentOutput::Intake(_) => Role::Intake,
            AgentOutput::Onboard(_) => Role::Onboard,
            AgentOutput::Implement(_) => Role::Implement,
            AgentOutput::Review(_) => Role::Review,
            AgentOutput::Diagnose(_) => Role::Diagnose,
            AgentOutput::Perform(_) => Role::Perform,
        }
    }

    /// The rules the result breaks (spec 12 section 4). Empty means it is accepted.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        match self {
            AgentOutput::Intake(o) => o.check(&mut out),
            AgentOutput::Onboard(o) => o.check(&mut out),
            AgentOutput::Implement(o) => o.check(&mut out),
            AgentOutput::Review(o) => o.check(&mut out),
            AgentOutput::Diagnose(o) => o.check(&mut out),
            AgentOutput::Perform(o) => o.check(&mut out),
        }
        shorten(&mut out);
        out
    }
}

// -------------------------------------------------------------------- rules

const MAX_DRAFT_REQUESTS: usize = 8;
const MAX_QUESTIONS: usize = 4;
const MAX_TITLE: usize = 80;
const MAX_PLAIN: usize = 400;
const MAX_CLASS: usize = 40;
const MAX_REASONS: usize = 50;

/// A runner is not trusted, so what is kept and sent back about its result has a limit.
pub(crate) fn shorten(reasons: &mut Vec<String>) {
    if reasons.len() > MAX_REASONS {
        let more = reasons.len() - MAX_REASONS;
        reasons.truncate(MAX_REASONS);
        reasons.push(format!("and {more} more like these"));
    }
}

fn filled(text: &str, at: &str, out: &mut Vec<String>) {
    if text.trim().is_empty() {
        out.push(format!("{at}: empty"));
    }
}

/// Text a person reads in the app: present, short, and not code.
fn plain(text: &str, at: &str, out: &mut Vec<String>) {
    filled(text, at, out);
    if text.chars().count() > MAX_PLAIN {
        out.push(format!("{at}: longer than {MAX_PLAIN} characters"));
    }
    if text.contains('`') || text.lines().any(|l| l.trim_start().starts_with("~~~")) {
        out.push(format!("{at}: holds code; write it in plain words"));
    }
}

fn file_name(name: &str, at: &str, out: &mut Vec<String>) {
    filled(name, at, out);
    if name.contains(['/', '\\']) || name.starts_with('.') {
        out.push(format!("{at}: must be a plain file name"));
    }
}

/// Lower-case words joined by `-`.
fn is_slug(text: &str) -> bool {
    text.len() <= MAX_CLASS
        && text.split('-').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

/// The definition of ready: something the factory itself can check.
fn criteria_rules(criteria: &[Criterion], at: &str, out: &mut Vec<String>) {
    if !criteria.iter().any(Criterion::machine_checked) {
        out.push(format!(
            "{at}: needs a command or a test the factory can run"
        ));
    }
    for (i, criterion) in criteria.iter().enumerate() {
        criterion.check(&format!("{at}[{i}]"), out);
    }
}

fn draft_rules(requests: &[DraftRequest], at: &str, least: usize, out: &mut Vec<String>) {
    if requests.len() < least || requests.len() > MAX_DRAFT_REQUESTS {
        out.push(format!(
            "{at}: {} requests, where {least} to {MAX_DRAFT_REQUESTS} are allowed",
            requests.len()
        ));
    }
    for (i, request) in requests.iter().enumerate() {
        let at = format!("{at}[{i}]");
        filled(&request.title, &format!("{at}.title"), out);
        if request.title.chars().count() > MAX_TITLE {
            out.push(format!("{at}.title: longer than {MAX_TITLE} characters"));
        }
        plain(&request.plain_summary, &format!("{at}.plain_summary"), out);
        filled(&request.body, &format!("{at}.body"), out);
        criteria_rules(&request.criteria, &format!("{at}.criteria"), out);
        if request.after.iter().any(|&earlier| earlier >= i) {
            out.push(format!("{at}.after: may only name an earlier request"));
        }
    }
}

fn question_rules(questions: &[Question], out: &mut Vec<String>) {
    if questions.len() > MAX_QUESTIONS {
        out.push(format!(
            "questions: more than {MAX_QUESTIONS} questions at once"
        ));
    }
    for (i, question) in questions.iter().enumerate() {
        question.check(&format!("questions[{i}]"), out);
    }
}

/// What the builder's and the task worker's results share.
fn work_rules(
    claim: AgentClaim,
    summary: &str,
    plain_summary: &str,
    questions: &[Question],
    discovered: &[Discovered],
    out: &mut Vec<String>,
) {
    filled(summary, "summary", out);
    // A finished result must say what it did; anything else it says is read too.
    if claim == AgentClaim::Done || !plain_summary.is_empty() {
        plain(plain_summary, "plain_summary", out);
    }
    if claim == AgentClaim::Blocked && questions.is_empty() {
        out.push("questions: a blocked result must ask what it is blocked on".to_string());
    }
    question_rules(questions, out);
    for (i, item) in discovered.iter().enumerate() {
        filled(&item.title, &format!("discovered[{i}].title"), out);
        filled(&item.body, &format!("discovered[{i}].body"), out);
    }
}

impl IntakeOutput {
    fn check(&self, out: &mut Vec<String>) {
        match self {
            IntakeOutput::Draft { requests } => {
                draft_rules(requests, "requests", 1, out);
                let criteria = requests.iter().flat_map(|r| &r.criteria);
                if criteria.into_iter().any(|c| c.fails_on().is_some()) {
                    out.push("requests: leave out fails_on; the factory sets it".to_string());
                }
            }
            IntakeOutput::Ask { questions } => {
                if questions.is_empty() {
                    out.push("questions: asking needs a question".to_string());
                }
                question_rules(questions, out);
            }
        }
    }
}

impl OnboardOutput {
    fn check(&self, out: &mut Vec<String>) {
        if !self.image.contains([':', '@']) {
            out.push("image: needs a version tag or a digest".to_string());
        }
        for (i, command) in self.setup.iter().enumerate() {
            filled(command, &format!("setup[{i}]"), out);
        }
        let mut ids = BTreeSet::new();
        for (i, check) in self.checks.iter().enumerate() {
            let at = format!("checks[{i}]");
            let id_ok = !check.id.is_empty()
                && check
                    .id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            if !id_ok {
                out.push(format!("{at}.id: lower-case letters, digits and hyphens"));
            }
            if !ids.insert(&check.id) {
                out.push(format!("{at}.id: used twice"));
            }
            if check.stage == GateStage::Merge {
                out.push(format!("{at}.stage: fast or full"));
            }
            filled(&check.run, &format!("{at}.run"), out);
            plain(&check.what, &format!("{at}.what"), out);
        }
        if self.checks.is_empty() {
            plain(&self.notes, "notes (no checks were proposed)", out);
        }
    }
}

impl ImplementOutput {
    fn check(&self, out: &mut Vec<String>) {
        work_rules(
            self.claim,
            &self.summary,
            &self.plain_summary,
            &self.questions,
            &self.discovered,
            out,
        );
        for (i, item) in self.evidence.iter().enumerate() {
            filled(&item.claim, &format!("evidence[{i}].claim"), out);
        }
    }
}

impl ReviewOutput {
    fn check(&self, out: &mut Vec<String>) {
        for (i, finding) in self.findings.iter().enumerate() {
            filled(&finding.claim, &format!("findings[{i}].claim"), out);
            if finding.line.is_some() && finding.file.is_none() {
                out.push(format!("findings[{i}].line: a line needs its file"));
            }
            if finding.class.as_deref().is_some_and(|c| !is_slug(c)) {
                out.push(format!(
                    "findings[{i}].class: lower-case words joined by -, at most {MAX_CLASS} characters"
                ));
            }
        }
    }
}

impl DiagnoseOutput {
    fn check(&self, out: &mut Vec<String>) {
        match self {
            DiagnoseOutput::Rewrite {
                why,
                body,
                criteria,
                effort: _,
            } => {
                plain(why, "why", out);
                filled(body, "body", out);
                criteria_rules(criteria, "criteria", out);
            }
            DiagnoseOutput::Split { why, children } => {
                plain(why, "why", out);
                draft_rules(children, "children", 2, out);
            }
            DiagnoseOutput::Environment { what } => plain(what, "what", out),
            DiagnoseOutput::Cancel { why } => plain(why, "why", out),
            DiagnoseOutput::Park { why, question } => {
                plain(why, "why", out);
                question.check("question", out);
            }
        }
    }
}

impl PerformOutput {
    fn check(&self, out: &mut Vec<String>) {
        work_rules(
            self.claim,
            &self.summary,
            &self.plain_summary,
            &self.questions,
            &self.discovered,
            out,
        );
        if self.claim == AgentClaim::Done && self.artifacts.is_empty() {
            out.push("artifacts: a finished task names what it produced".to_string());
        }
        for (i, name) in self.artifacts.iter().enumerate() {
            file_name(name, &format!("artifacts[{i}]"), out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(blocking: bool, evidence: &str) -> Finding {
        Finding {
            kind: FindingKind::Defect,
            blocking,
            file: Some("a.rs".into()),
            line: Some(1),
            claim: "c".into(),
            evidence: evidence.into(),
            class: None,
        }
    }

    #[test]
    fn a_blocking_finding_needs_proof() {
        assert!(finding(true, "ran x").blocks());
        assert!(!finding(true, "  ").blocks());
        assert!(finding(true, "").is_downgraded());
        assert!(!finding(false, "").is_downgraded());
    }

    fn question(options: &[&str], recommended: usize, effects: &[&str]) -> Question {
        Question {
            text: "Which one?".into(),
            options: options.iter().map(|o| (*o).to_string()).collect(),
            recommended,
            reversible: true,
            effects: effects.iter().map(|o| (*o).to_string()).collect(),
        }
    }

    fn broken(question: &Question) -> Vec<String> {
        let mut out = Vec::new();
        question.check("q", &mut out);
        out
    }

    #[test]
    fn g3_a_question_needs_two_distinct_options_and_a_real_recommendation() {
        assert!(broken(&question(&["Yes", "No"], 1, &[])).is_empty());
        assert!(broken(&question(&["Yes", "No"], 0, &["It goes.", "It stays."])).is_empty());
        for bad in [
            question(&["Yes"], 0, &[]),
            question(&["Yes", "Yes"], 0, &[]),
            question(&["Yes", "No"], 2, &[]),
            question(&["Yes", "Run `it`"], 0, &[]),
            question(&["Yes", "No"], 0, &["Only one."]),
            question(&["Yes", "No"], 0, &["It goes.", " "]),
        ] {
            assert!(!broken(&bad).is_empty(), "{bad:?}");
        }
    }

    #[test]
    fn g3_plain_text_is_present_short_and_not_code() {
        let of = |text: &str| {
            let mut out = Vec::new();
            plain(text, "t", &mut out);
            out
        };
        assert!(of("It works.").is_empty());
        assert!(of(&"é".repeat(MAX_PLAIN)).is_empty());
        for bad in [
            "",
            "  ",
            "Run `make`.",
            "See:\n  ~~~\nmake\n~~~",
            &"a".repeat(MAX_PLAIN + 1),
        ] {
            assert!(!of(bad).is_empty(), "{bad:?}");
        }
    }

    #[test]
    fn g3_a_finding_class_is_a_short_slug() {
        for good in ["a", "unchecked-input", "utf-8", &"a".repeat(MAX_CLASS)] {
            assert!(is_slug(good), "{good}");
        }
        for bad in ["", "A", "a b", "a_b", "-a", "a-", "a--b", &"a".repeat(41)] {
            assert!(!is_slug(bad), "{bad}");
        }
        let mut one = finding(false, "");
        one.class = Some("Not a slug".into());
        let out = AgentOutput::Review(ReviewOutput {
            findings: vec![one],
        });
        assert!(out.problems()[0].contains("findings[0].class"));
    }

    #[test]
    fn g3_a_proposed_check_has_a_kind_and_is_fast_or_full() {
        let text = r#"{"id":"t","stage":"fast","run":"make","what":"Tests."}"#;
        let mut check: ProposedCheck = serde_json::from_str(text).unwrap();
        assert_eq!(check.kind, CheckKind::Other);
        let typed = text.replace('}', r#","kind":"types"}"#);
        let read: ProposedCheck = serde_json::from_str(&typed).unwrap();
        assert_eq!(read.kind, CheckKind::Types);
        check.stage = GateStage::Merge;
        let out = AgentOutput::Onboard(OnboardOutput {
            image: "a:1".into(),
            setup: Vec::new(),
            checks: vec![check],
            notes: String::new(),
        });
        assert_eq!(out.problems(), ["checks[0].stage: fast or full"]);
    }

    #[test]
    fn g3_a_test_criterion_names_the_commit_it_must_fail_on_only_when_it_has_one() {
        let text = r#"{"kind":"test","selector":"t","says":"It holds."}"#;
        let mut one: Criterion = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&one).unwrap(), text);
        if let Criterion::Test { fails_on, .. } = &mut one {
            assert_eq!(*fails_on, None);
            *fails_on = Some(CommitSha::zero());
        }
        let written = serde_json::to_string(&one).unwrap();
        assert!(written.contains("fails_on"));
        assert_eq!(serde_json::from_str::<Criterion>(&written).unwrap(), one);
        let bad = text.replace('}', r#","fails_on":"main"}"#);
        assert!(serde_json::from_str::<Criterion>(&bad).is_err());
    }

    #[test]
    fn g3_a_draft_may_not_choose_the_commit_a_test_must_fail_on() {
        let out = AgentOutput::Intake(IntakeOutput::Draft {
            requests: vec![DraftRequest {
                title: "t".into(),
                plain_summary: "It holds.".into(),
                body: "b".into(),
                criteria: vec![Criterion::Test {
                    selector: "t".into(),
                    says: "It holds.".into(),
                    fails_on: Some(CommitSha::zero()),
                }],
                profile: Profile::Small,
                after: Vec::new(),
            }],
        });
        let problems = out.problems();
        assert!(
            problems.iter().any(|p| p.contains("fails_on")),
            "{problems:?}"
        );
    }

    #[test]
    fn g3_a_huge_result_is_judged_quickly_and_answered_shortly() {
        let started = std::time::Instant::now();
        let many = Question {
            text: "Which one?".into(),
            options: (0..200_000).map(|i| format!("o{i}")).collect(),
            recommended: 0,
            reversible: true,
            effects: Vec::new(),
        };
        assert!(broken(&many).is_empty());
        let check = |i: usize| ProposedCheck {
            id: format!("c{i}"),
            stage: GateStage::Fast,
            run: "make".into(),
            what: "Tests.".into(),
            kind: CheckKind::Other,
        };
        let onboard = AgentOutput::Onboard(OnboardOutput {
            image: "a:1".into(),
            setup: Vec::new(),
            checks: (0..200_000).map(check).collect(),
            notes: String::new(),
        });
        assert!(onboard.problems().is_empty());
        // Comparing every pair would be 40,000 million comparisons.
        assert!(started.elapsed() < std::time::Duration::from_secs(30));
        let mut empty = finding(false, "");
        empty.claim = String::new();
        let review = AgentOutput::Review(ReviewOutput {
            findings: vec![empty; 1000],
        });
        let reasons = review.problems();
        assert_eq!(reasons.len(), 51);
        assert_eq!(reasons[50], "and 950 more like these");
    }

    #[test]
    fn g3_an_unknown_field_is_refused() {
        for text in [
            r#"{"role":"review","result":{"findings":[],"mood":1}}"#,
            r#"{"role":"diagnose","result":{"action":"cancel","why":"No.","what":"x"}}"#,
            r#"{"role":"implement","result":{"claim":"done","summary":"s"}}"#,
        ] {
            assert!(serde_json::from_str::<AgentOutput>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn output_round_trips_with_its_role() {
        let out = AgentOutput::Diagnose(DiagnoseOutput::Cancel {
            why: "no longer needed".into(),
        });
        let json = serde_json::to_string(&out).unwrap();
        assert_eq!(serde_json::from_str::<AgentOutput>(&json).unwrap(), out);
        assert_eq!(out.role(), Role::Diagnose);
        let review = AgentOutput::Review(ReviewOutput {
            findings: vec![finding(true, "e")],
        });
        let json = serde_json::to_string(&review).unwrap();
        assert_eq!(serde_json::from_str::<AgentOutput>(&json).unwrap(), review);
    }
}
