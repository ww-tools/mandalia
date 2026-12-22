//! Work a person waits for that has no ticket yet (spec 11 sections 4.2 and 4.3): a draft of
//! requests made from what they typed, and the proposal of how to set a project up. Each is
//! worked on by a run of its project; its state says how that ended.

use crate::command::ProbeAnswer;
use crate::manifest::{Env, ImageSource};
use crate::output::{DraftRequest, ProposedCheck, Question};
use crate::time::Time;
use crate::types::{DraftId, GateStage, ProjectId, ProjectKey, RunId, TicketId};
use serde::{Deserialize, Serialize};

/// The most a person may type for one draft, in characters.
pub const DRAFT_TEXT_MOST: usize = 20_000;

/// One request of a draft, after the factory checked it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drafted {
    /// `after` counts within the requests that are left.
    pub request: DraftRequest,
    /// Open requests it waits for, because the part it waited for repeats one of them.
    pub also_after: Vec<TicketId>,
}

/// What the planner proposed and the factory is still trying out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingDraft {
    pub requests: Vec<Drafted>,
    /// The open request that a dropped part repeats.
    pub duplicate_of: Option<TicketId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DraftState {
    Drafting {
        pending: Option<PendingDraft>,
    },
    Ready {
        requests: Vec<Drafted>,
        duplicate_of: Option<TicketId>,
    },
    Question {
        questions: Vec<Question>,
    },
    /// `reason` is a sentence a person can read.
    Failed {
        reason: String,
    },
    Started {
        tickets: Vec<TicketId>,
    },
    Dropped,
}

/// An earlier round of a draft: what was typed and what came back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Round {
    pub text: String,
    pub came_back: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub id: DraftId,
    pub project: ProjectId,
    pub text: String,
    pub earlier: Vec<Round>,
    pub state: DraftState,
    pub created_at: Time,
    /// When the state last changed; old drafts are pruned by it.
    pub changed_at: Time,
    /// The run that drafts it, or did last.
    pub run: RunId,
}

impl Draft {
    pub(crate) fn is_drafting(&self) -> bool {
        matches!(self.state, DraftState::Drafting { .. })
    }
}

/// How a project could be set up and checked, with how each command went when it was tried.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub image: String,
    pub setup: Vec<String>,
    pub checks: Vec<ProposedCheck>,
    pub notes: String,
    /// One answer for each of `setup`.
    pub setup_answers: Vec<ProbeAnswer>,
    /// One answer for each of `checks`.
    pub answers: Vec<ProbeAnswer>,
    /// The image it names is not on this computer, so nothing could be tried.
    pub image_missing: bool,
}

impl Proposal {
    /// The project setup file this proposal stands for: the commands that could be tried. An
    /// image that is not here is left out, so that what is saved can be used.
    pub fn manifest(&self, key: &ProjectKey, default_branch: &str) -> String {
        let mut out = format!(
            "key = {}\ndefault_branch = {}\n",
            quoted(key.as_str()),
            quoted(default_branch)
        );
        if !self.image_missing {
            let setup: Vec<String> = self
                .setup
                .iter()
                .zip(&self.setup_answers)
                .filter(|(_, answer)| !matches!(answer, ProbeAnswer::CouldNotRun { .. }))
                .map(|(s, _)| quoted(s))
                .collect();
            out.push_str(&format!(
                "\n[env]\nimage = {}\nsetup = [{}]\n",
                quoted(&self.image),
                setup.join(", ")
            ));
        }
        for (check, answer) in self.checks.iter().zip(&self.answers) {
            if matches!(answer, ProbeAnswer::CouldNotRun { .. }) {
                continue;
            }
            let stage = match check.stage {
                GateStage::Fast => "fast",
                GateStage::Full => "full",
                GateStage::Merge => "merge",
            };
            out.push_str(&format!(
                "\n[[gate]]\nid = {}\nstage = \"{stage}\"\nrun = {}\n",
                quoted(&check.id),
                quoted(&check.run)
            ));
        }
        out
    }

    /// The environment its commands are tried in.
    pub(crate) fn env(image: &str, setup: &[String]) -> Env {
        Env {
            source: ImageSource::Image(image.to_string()),
            caches: Vec::new(),
            setup: setup.to_vec(),
        }
    }
}

/// A TOML basic string.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum OnboardState {
    Reading {
        /// What the agent proposed, while its commands are tried.
        proposed: Option<Box<crate::output::OnboardOutput>>,
    },
    Ready {
        proposal: Box<Proposal>,
    },
    Failed {
        reason: String,
    },
    Accepted {
        ticket: TicketId,
    },
}

/// The setting up of one project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Onboarding {
    pub project: ProjectId,
    pub state: OnboardState,
    pub run: RunId,
}

impl Onboarding {
    pub(crate) fn is_reading(&self) -> bool {
        matches!(self.state, OnboardState::Reading { .. })
    }
}
