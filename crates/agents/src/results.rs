//! What each role must return. The kernel parses an agent's result into one of
//! these types and refuses anything else, so a role's output is a contract the
//! kernel checks, not a convention a prompt asks for.

use crate::ResultKind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Done,
    Blocked,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Small,
    Standard,
    Large,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkKind {
    Change,
    Task,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Fast,
    Full,
}

/// One "done when" line. `says` is the same condition as a plain sentence, for
/// a person who does not read commands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Criterion {
    Command { run: String, says: String },
    Test { selector: String, says: String },
    Artifact { name: String, shows: String },
    Judgement { text: String },
}

impl Criterion {
    /// True when the factory can decide it without a model.
    pub(crate) fn machine_checked(&self) -> bool {
        match self {
            Criterion::Command { .. } | Criterion::Test { .. } => true,
            Criterion::Artifact { .. } | Criterion::Judgement { .. } => false,
        }
    }

    fn problems(&self, at: &str, out: &mut Vec<String>) {
        match self {
            Criterion::Command { run, says } => {
                filled(run, &format!("{at}.run"), out);
                plain(says, &format!("{at}.says"), out);
            }
            Criterion::Test { selector, says } => {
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
}

impl Question {
    fn problems(&self, at: &str, out: &mut Vec<String>) {
        plain(&self.text, &format!("{at}.text"), out);
        if self.options.len() < 2 {
            out.push(format!(
                "{at}.options: a question needs at least two options"
            ));
        }
        for (i, option) in self.options.iter().enumerate() {
            filled(option, &format!("{at}.options[{i}]"), out);
            if self.options[..i].contains(option) {
                out.push(format!("{at}.options[{i}]: the same option twice"));
            }
        }
        if self.recommended >= self.options.len() {
            out.push(format!("{at}.recommended: not one of the options"));
        }
    }
}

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

/// A request as the planner drafts it, before a person presses Start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DraftRequest {
    pub title: String,
    pub plain_summary: String,
    pub body: String,
    pub criteria: Vec<Criterion>,
    pub effort: Size,
    /// Positions of earlier requests in the same draft this one waits for.
    #[serde(default)]
    pub after: Vec<usize>,
}

pub(crate) const MAX_DRAFT_REQUESTS: usize = 8;
pub(crate) const MAX_QUESTIONS: usize = 4;
const MAX_TITLE: usize = 80;
const MAX_PLAIN: usize = 400;

fn draft_problems(requests: &[DraftRequest], at: &str, least: usize, out: &mut Vec<String>) {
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
        criteria_problems(&request.criteria, &format!("{at}.criteria"), out);
        if request.after.iter().any(|&earlier| earlier >= i) {
            out.push(format!("{at}.after: may only name an earlier request"));
        }
    }
}

/// The definition of ready: something the factory itself can check.
fn criteria_problems(criteria: &[Criterion], at: &str, out: &mut Vec<String>) {
    if !criteria.iter().any(Criterion::machine_checked) {
        out.push(format!(
            "{at}: needs a command or a test the factory can run"
        ));
    }
    for (i, criterion) in criteria.iter().enumerate() {
        criterion.problems(&format!("{at}[{i}]"), out);
    }
}

fn question_problems(questions: &[Question], at: &str, out: &mut Vec<String>) {
    if questions.len() > MAX_QUESTIONS {
        out.push(format!("{at}: more than {MAX_QUESTIONS} questions at once"));
    }
    for (i, question) in questions.iter().enumerate() {
        question.problems(&format!("{at}[{i}]"), out);
    }
}

fn discovered_problems(discovered: &[Discovered], out: &mut Vec<String>) {
    for (i, item) in discovered.iter().enumerate() {
        filled(&item.title, &format!("discovered[{i}].title"), out);
        filled(&item.body, &format!("discovered[{i}].body"), out);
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
    if text.contains('`') {
        out.push(format!("{at}: holds code; write it in plain words"));
    }
}

fn file_name(name: &str, at: &str, out: &mut Vec<String>) {
    filled(name, at, out);
    if name.contains(['/', '\\']) || name.starts_with('.') {
        out.push(format!("{at}: must be a plain file name"));
    }
}

// ------------------------------------------------------------------ planner

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum IntakeResult {
    Draft { requests: Vec<DraftRequest> },
    Ask { questions: Vec<Question> },
}

impl IntakeResult {
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        match self {
            IntakeResult::Draft { requests } => draft_problems(requests, "requests", 1, &mut out),
            IntakeResult::Ask { questions } => {
                if questions.is_empty() {
                    out.push("questions: asking needs a question".to_string());
                }
                question_problems(questions, "questions", &mut out);
            }
        }
        out
    }
}

// ------------------------------------------------------------ project setup

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedCheck {
    pub id: String,
    pub stage: Stage,
    pub run: String,
    pub what: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnboardResult {
    pub image: String,
    #[serde(default)]
    pub setup: Vec<String>,
    pub checks: Vec<ProposedCheck>,
    #[serde(default)]
    pub notes: String,
}

impl OnboardResult {
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.image.contains([':', '@']) {
            out.push("image: needs a version tag or a digest".to_string());
        }
        for (i, command) in self.setup.iter().enumerate() {
            filled(command, &format!("setup[{i}]"), &mut out);
        }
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
            if self.checks[..i]
                .iter()
                .any(|earlier| earlier.id == check.id)
            {
                out.push(format!("{at}.id: used twice"));
            }
            filled(&check.run, &format!("{at}.run"), &mut out);
            plain(&check.what, &format!("{at}.what"), &mut out);
        }
        if self.checks.is_empty() {
            plain(&self.notes, "notes (no checks were proposed)", &mut out);
        }
        out
    }
}

// ------------------------------------------------------------------ builder

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImplementResult {
    pub outcome: Outcome,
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

impl ImplementResult {
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        work_problems(
            self.outcome,
            &self.summary,
            &self.plain_summary,
            &self.questions,
            &self.discovered,
            &mut out,
        );
        for (i, item) in self.evidence.iter().enumerate() {
            filled(&item.claim, &format!("evidence[{i}].claim"), &mut out);
        }
        out
    }
}

fn work_problems(
    outcome: Outcome,
    summary: &str,
    plain_summary: &str,
    questions: &[Question],
    discovered: &[Discovered],
    out: &mut Vec<String>,
) {
    filled(summary, "summary", out);
    match outcome {
        Outcome::Done => plain(plain_summary, "plain_summary", out),
        Outcome::Blocked if questions.is_empty() => {
            out.push("questions: a blocked result must ask what it is blocked on".to_string());
        }
        Outcome::Blocked | Outcome::Failed => {}
    }
    question_problems(questions, "questions", out);
    discovered_problems(discovered, out);
}

// ----------------------------------------------------------------- reviewer

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
}

impl Finding {
    /// A blocking finding only blocks if it comes with proof.
    pub(crate) fn blocks(&self) -> bool {
        self.blocking && !self.evidence.trim().is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewResult {
    pub findings: Vec<Finding>,
}

/// The kernel's verdict on a review. The reviewer reports; it does not decide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub pass: bool,
    /// Blocking findings that carried no proof and so count as notes.
    pub downgraded: usize,
}

impl ReviewResult {
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (i, finding) in self.findings.iter().enumerate() {
            filled(&finding.claim, &format!("findings[{i}].claim"), &mut out);
            if finding.line.is_some() && finding.file.is_none() {
                out.push(format!("findings[{i}].line: a line needs its file"));
            }
        }
        out
    }

    pub fn verdict(&self) -> Verdict {
        Verdict {
            pass: !self.findings.iter().any(Finding::blocks),
            downgraded: self
                .findings
                .iter()
                .filter(|finding| finding.blocking && !finding.blocks())
                .count(),
        }
    }
}

// ------------------------------------------------------------ troubleshooter

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum DiagnoseResult {
    Rewrite {
        why: String,
        body: String,
        criteria: Vec<Criterion>,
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

impl DiagnoseResult {
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        match self {
            DiagnoseResult::Rewrite {
                why,
                body,
                criteria,
            } => {
                plain(why, "why", &mut out);
                filled(body, "body", &mut out);
                criteria_problems(criteria, "criteria", &mut out);
            }
            DiagnoseResult::Split { why, children } => {
                plain(why, "why", &mut out);
                draft_problems(children, "children", 2, &mut out);
            }
            DiagnoseResult::Environment { what } => plain(what, "what", &mut out),
            DiagnoseResult::Cancel { why } => plain(why, "why", &mut out),
            DiagnoseResult::Park { why, question } => {
                plain(why, "why", &mut out);
                question.problems("question", &mut out);
            }
        }
        out
    }
}

// -------------------------------------------------------------- task worker

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerformResult {
    pub outcome: Outcome,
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

impl PerformResult {
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        work_problems(
            self.outcome,
            &self.summary,
            &self.plain_summary,
            &self.questions,
            &self.discovered,
            &mut out,
        );
        if self.outcome == Outcome::Done && self.artifacts.is_empty() {
            out.push("artifacts: a finished task names what it produced".to_string());
        }
        for (i, name) in self.artifacts.iter().enumerate() {
            file_name(name, &format!("artifacts[{i}]"), &mut out);
        }
        out
    }
}

// ------------------------------------------------------------------ parsing

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentResult {
    Intake(IntakeResult),
    Onboard(OnboardResult),
    Implement(ImplementResult),
    Review(ReviewResult),
    Diagnose(DiagnoseResult),
    Perform(PerformResult),
}

impl AgentResult {
    pub fn problems(&self) -> Vec<String> {
        match self {
            AgentResult::Intake(result) => result.problems(),
            AgentResult::Onboard(result) => result.problems(),
            AgentResult::Implement(result) => result.problems(),
            AgentResult::Review(result) => result.problems(),
            AgentResult::Diagnose(result) => result.problems(),
            AgentResult::Perform(result) => result.problems(),
        }
    }
}

/// Reads what a role wrote to `/out/result.json`. A result that does not have
/// the role's shape, or breaks one of its rules, is refused with every reason,
/// which the kernel hands back to the agent once before counting a failure.
pub fn parse(kind: ResultKind, json: &str) -> Result<AgentResult, Vec<String>> {
    let shape = |e: serde_json::Error| vec![format!("not a {} result: {e}", kind.as_str())];
    let result = match kind {
        ResultKind::Intake => AgentResult::Intake(serde_json::from_str(json).map_err(shape)?),
        ResultKind::Onboard => AgentResult::Onboard(serde_json::from_str(json).map_err(shape)?),
        ResultKind::Implement => AgentResult::Implement(serde_json::from_str(json).map_err(shape)?),
        ResultKind::Review => AgentResult::Review(serde_json::from_str(json).map_err(shape)?),
        ResultKind::Diagnose => AgentResult::Diagnose(serde_json::from_str(json).map_err(shape)?),
        ResultKind::Perform => AgentResult::Perform(serde_json::from_str(json).map_err(shape)?),
    };
    let problems = result.problems();
    if problems.is_empty() {
        Ok(result)
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(options: &[&str], recommended: usize) -> Question {
        Question {
            text: "Which one?".to_string(),
            options: options.iter().map(|o| (*o).to_string()).collect(),
            recommended,
            reversible: true,
        }
    }

    #[test]
    fn a_question_needs_two_distinct_options_and_a_real_recommendation() {
        let mut out = Vec::new();
        question(&["Yes", "No"], 0).problems("q", &mut out);
        assert!(out.is_empty(), "{out:?}");
        for bad in [
            question(&["Yes"], 0),
            question(&["Yes", "Yes"], 0),
            question(&["Yes", "No"], 2),
        ] {
            let mut out = Vec::new();
            bad.problems("q", &mut out);
            assert!(!out.is_empty(), "{bad:?}");
        }
    }

    #[test]
    fn a_draft_without_anything_the_factory_can_run_is_refused() {
        let json = r#"{"outcome":"draft","requests":[{"title":"Make it nicer",
            "plain_summary":"It looks nicer.","body":"Improve the look.",
            "criteria":[{"kind":"judgement","text":"It looks nicer."}],"effort":"small"}]}"#;
        let problems = parse(ResultKind::Intake, json).unwrap_err();
        assert!(problems[0].contains("a command or a test"), "{problems:?}");
    }

    #[test]
    fn a_draft_may_only_wait_for_an_earlier_request() {
        let json = r#"{"outcome":"draft","requests":[{"title":"A","plain_summary":"A.",
            "body":"A","criteria":[{"kind":"command","run":"true","says":"It runs."}],
            "effort":"small","after":[0]}]}"#;
        let problems = parse(ResultKind::Intake, json).unwrap_err();
        assert!(problems[0].contains("earlier request"), "{problems:?}");
    }

    #[test]
    fn text_for_a_person_may_not_hold_code() {
        let json = r#"{"outcome":"done","summary":"Did it.",
            "plain_summary":"Run `pnpm dev` to see it."}"#;
        let problems = parse(ResultKind::Implement, json).unwrap_err();
        assert!(problems[0].contains("plain words"), "{problems:?}");
    }

    #[test]
    fn a_blocked_result_must_ask_and_an_unknown_field_is_refused() {
        let blocked = r#"{"outcome":"blocked","summary":"Cannot continue."}"#;
        assert!(parse(ResultKind::Implement, blocked).is_err());
        let extra = r#"{"outcome":"failed","summary":"x","mood":"sorry"}"#;
        let problems = parse(ResultKind::Implement, extra).unwrap_err();
        assert!(
            problems[0].contains("not a implement result"),
            "{problems:?}"
        );
    }

    #[test]
    fn a_review_blocks_only_with_proof() {
        let finding = |blocking, evidence: &str| Finding {
            kind: FindingKind::Defect,
            blocking,
            file: None,
            line: None,
            claim: "Wrong.".to_string(),
            evidence: evidence.to_string(),
        };
        let proven = ReviewResult {
            findings: vec![finding(true, "ran x: failed")],
        };
        assert_eq!(
            proven.verdict(),
            Verdict {
                pass: false,
                downgraded: 0
            }
        );
        let unproven = ReviewResult {
            findings: vec![finding(true, " "), finding(false, "")],
        };
        assert_eq!(
            unproven.verdict(),
            Verdict {
                pass: true,
                downgraded: 1
            }
        );
        assert_eq!(
            ReviewResult { findings: vec![] }.verdict(),
            Verdict {
                pass: true,
                downgraded: 0
            }
        );
    }

    #[test]
    fn a_diagnosis_is_exactly_one_action() {
        let two = r#"{"action":"cancel","why":"Not needed.","what":"also this"}"#;
        assert!(parse(ResultKind::Diagnose, two).is_err());
        let none = r#"{"why":"Not needed."}"#;
        assert!(parse(ResultKind::Diagnose, none).is_err());
        let one_child = r#"{"action":"split","why":"Too big.","children":[{"title":"A",
            "plain_summary":"A.","body":"A","criteria":[{"kind":"command","run":"true",
            "says":"It runs."}],"effort":"small"}]}"#;
        assert!(parse(ResultKind::Diagnose, one_child).is_err());
    }

    #[test]
    fn a_proposed_image_needs_a_version_and_a_task_names_plain_files() {
        let image = r#"{"image":"node","checks":[],"notes":"No checks found."}"#;
        assert!(parse(ResultKind::Onboard, image).is_err());
        let path = r#"{"outcome":"done","summary":"s","plain_summary":"p",
            "artifacts":["../secrets.txt"]}"#;
        assert!(parse(ResultKind::Perform, path).is_err());
    }
}
