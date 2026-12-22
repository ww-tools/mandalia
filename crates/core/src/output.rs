//! What an agent returns, as the domain sees it. These are the domain's own
//! copies of the six result shapes: the engine converts from the agents crate's
//! parsed types, so this crate depends on nothing of theirs.

use crate::types::{GateStage, Profile, Role};
use serde::{Deserialize, Serialize};

/// One "done when" line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Criterion {
    /// A command that must exit 0 in the project's container.
    Command { run: String, says: String },
    /// A test selector that must exist, fail on the base and pass on the head.
    Test { selector: String, says: String },
    /// A named file or screenshot the change must produce.
    Artifact { name: String, shows: String },
    /// Prose the reviewer assesses against the diff.
    Judgement { text: String },
}

impl Criterion {
    /// True when the kernel can decide it without a model.
    pub(crate) fn machine_checked(&self) -> bool {
        match self {
            Criterion::Command { .. } | Criterion::Test { .. } => true,
            Criterion::Artifact { .. } | Criterion::Judgement { .. } => false,
        }
    }
}

/// A decision for a person: always choices, always a recommendation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub text: String,
    pub options: Vec<String>,
    /// Position in `options` of the recommended one.
    pub recommended: usize,
    /// Only a reversible choice may fall back to its default at a deadline.
    pub reversible: bool,
}

impl Question {
    /// What can be decided from the value alone.
    pub(crate) fn is_well_formed(&self) -> bool {
        self.options.len() >= 2
            && self.recommended < self.options.len()
            && !self.text.trim().is_empty()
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
pub struct Discovered {
    pub kind: WorkKind,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub claim: String,
    pub command: String,
    pub output: String,
}

/// A request as the planner or the troubleshooter drafts it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftRequest {
    pub title: String,
    pub plain_summary: String,
    pub body: String,
    pub criteria: Vec<Criterion>,
    pub profile: Profile,
    /// Positions of earlier requests in the same draft this one waits for.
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
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum IntakeOutput {
    Draft { requests: Vec<DraftRequest> },
    Ask { questions: Vec<Question> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedCheck {
    pub id: String,
    pub stage: GateStage,
    pub run: String,
    pub what: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnboardOutput {
    pub image: String,
    pub setup: Vec<String>,
    pub checks: Vec<ProposedCheck>,
    pub notes: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImplementOutput {
    pub claim: AgentClaim,
    pub summary: String,
    pub plain_summary: String,
    pub evidence: Vec<Evidence>,
    pub questions: Vec<Question>,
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
pub struct Finding {
    pub kind: FindingKind,
    pub blocking: bool,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub claim: String,
    pub evidence: String,
}

impl Finding {
    /// A blocking finding only blocks if it comes with proof.
    pub fn blocks(&self) -> bool {
        self.blocking && !self.evidence.trim().is_empty()
    }
    /// Marked blocking but without proof: it counts as a note and is recorded.
    pub(crate) fn is_downgraded(&self) -> bool {
        self.blocking && !self.blocks()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewOutput {
    pub findings: Vec<Finding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum DiagnoseOutput {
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PerformOutput {
    pub claim: AgentClaim,
    pub summary: String,
    pub plain_summary: String,
    pub artifacts: Vec<String>,
    pub questions: Vec<Question>,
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(blocking: bool, evidence: &str) -> Finding {
        Finding {
            kind: FindingKind::Defect,
            blocking,
            file: None,
            line: None,
            claim: "c".into(),
            evidence: evidence.into(),
        }
    }

    #[test]
    fn a_blocking_finding_needs_proof() {
        assert!(finding(true, "ran x").blocks());
        assert!(!finding(true, "  ").blocks());
        assert!(finding(true, "").is_downgraded());
        assert!(!finding(false, "").is_downgraded());
    }

    #[test]
    fn questions_need_two_options_and_a_recommendation() {
        let mut q = Question {
            text: "t".into(),
            options: vec!["a".into(), "b".into()],
            recommended: 1,
            reversible: true,
        };
        assert!(q.is_well_formed());
        q.recommended = 2;
        assert!(!q.is_well_formed());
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
