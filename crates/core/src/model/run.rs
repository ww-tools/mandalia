//! Runs and steps (spec 04 section 2).

use crate::command::ProbeRow;
use crate::manifest::{Env, Manifest};
use crate::time::{Span, Time};
use crate::types::{
    AttemptId, BlobHash, CommitSha, GateStage, Network, PipelineRef, Profile, ProjectId, Role,
    RunId, ScheduleId, StepId, StepName, TicketId,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Pending,
    Running,
    Waiting,
    Succeeded,
    Failed,
    Cancelled,
}

impl RunState {
    pub fn is_terminal(self) -> bool {
        match self {
            RunState::Succeeded | RunState::Failed | RunState::Cancelled => true,
            RunState::Pending | RunState::Running | RunState::Waiting => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Pending,
    Ready,
    Leased,
    Running,
    Succeeded,
    Failed,
    Skipped,
    Cancelled,
}

impl StepState {
    pub fn is_terminal(self) -> bool {
        match self {
            StepState::Succeeded
            | StepState::Failed
            | StepState::Skipped
            | StepState::Cancelled => true,
            StepState::Pending | StepState::Ready | StepState::Leased | StepState::Running => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Ticket,
    Schedule(ScheduleId),
    Manual,
}

/// Which executor a step uses (the data-free view of `StepSpec`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Executor {
    Agent(Role),
    Command,
    Gates,
    Review,
    Merge,
    Approval,
    Publish,
    Probe,
}

/// What a step does, with the data its executor needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepSpec {
    Agent {
        role: Role,
        /// The previous review's or verify's findings, stored as a blob (`/in/findings.json`).
        rework: Option<BlobHash>,
        /// Continue the branch to resolve a conflict with main (not a work failure).
        conflict_resolution: bool,
        /// A project pipeline step's own instruction.
        brief: Option<String>,
    },
    Command {
        run: String,
        network: Network,
        outputs: Vec<String>,
    },
    /// `verify` in the change pipeline: the stages, then criteria and mechanical checks.
    Gates {
        stages: Vec<GateStage>,
        with_criteria: bool,
    },
    Review,
    Merge,
    Approval {
        default_approved: bool,
        /// How long after the question is asked the default applies.
        within: Span,
    },
    Publish {
        outputs: Vec<String>,
    },
    /// Find out whether commands can run on the code at `at`. The answers are the step's
    /// `probed`.
    Probe {
        at: CommitSha,
        env: Env,
        checks: Vec<String>,
    },
}

impl StepSpec {
    pub fn executor(&self) -> Executor {
        match self {
            StepSpec::Agent { role, .. } => Executor::Agent(*role),
            StepSpec::Command { .. } => Executor::Command,
            StepSpec::Gates { .. } => Executor::Gates,
            StepSpec::Review => Executor::Review,
            StepSpec::Merge => Executor::Merge,
            StepSpec::Approval { .. } => Executor::Approval,
            StepSpec::Publish { .. } => Executor::Publish,
            StepSpec::Probe { .. } => Executor::Probe,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: StepId,
    pub run: RunId,
    pub name: StepName,
    pub state: StepState,
    pub needs: Vec<StepId>,
    pub labels: Vec<String>,
    /// Capacity units it takes on a runner.
    pub weight: u32,
    pub timeout: Span,
    pub no_progress_timeout: Span,
    pub profile: Profile,
    pub attempts: Vec<AttemptId>,
    /// Environment failures in a row, for the backoff; reset by any other outcome.
    pub env_failures_in_row: u32,
    /// Do not offer this step before this time (backoff).
    pub not_before: Option<Time>,
    /// Held once because its path hints overlap running work in its project; the next
    /// look lets it through (spec 04 section 8: a soft preference, skip once).
    pub skipped_once: bool,
    pub spec: StepSpec,
    pub inputs: Vec<String>,
    pub summary: String,
    /// Why the last result of this step was refused. A refused result is handed back once
    /// (the step runs again with these reasons, not counted); a second one is `no_result`.
    pub handed_back: Vec<String>,
    /// What a `probe` step found, one row for each of its commands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub probed: Vec<ProbeRow>,
    /// The refusal reasons of the step this one replaces, said again in its brief.
    pub carried: Vec<String>,
}

impl Step {
    pub fn executor(&self) -> Executor {
        self.spec.executor()
    }

    /// The role of an agent step (a review step is the reviewer's), or none for any other.
    pub fn agent_role(&self) -> Option<Role> {
        match &self.spec {
            StepSpec::Agent { role, .. } => Some(*role),
            StepSpec::Review => Some(Role::Review),
            StepSpec::Command { .. }
            | StepSpec::Gates { .. }
            | StepSpec::Merge
            | StepSpec::Approval { .. }
            | StepSpec::Publish { .. }
            | StepSpec::Probe { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: RunId,
    pub project: ProjectId,
    pub pipeline: PipelineRef,
    pub ticket: Option<TicketId>,
    pub trigger: Trigger,
    pub state: RunState,
    pub steps: Vec<StepId>,
    pub created: Time,
    pub finished: Option<Time>,
    /// The manifest as it was when the run started: changing it later changes nothing here.
    pub manifest: Manifest,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_states() {
        assert!(RunState::Cancelled.is_terminal());
        assert!(!RunState::Waiting.is_terminal());
        assert!(StepState::Skipped.is_terminal());
        assert!(!StepState::Leased.is_terminal());
    }

    #[test]
    fn a_spec_names_its_executor() {
        let spec = StepSpec::Agent {
            role: Role::Implement,
            rework: None,
            conflict_resolution: true,
            brief: None,
        };
        assert_eq!(spec.executor(), Executor::Agent(Role::Implement));
        assert_eq!(StepSpec::Review.executor(), Executor::Review);
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(serde_json::from_str::<StepSpec>(&json).unwrap(), spec);
    }

    #[test]
    fn a_run_round_trips() {
        let run = Run {
            id: RunId::new(1),
            project: ProjectId::parse("app").unwrap(),
            pipeline: PipelineRef::Change,
            ticket: Some(TicketId::parse("APP-1").unwrap()),
            trigger: Trigger::Schedule(ScheduleId::parse("nightly").unwrap()),
            state: RunState::Running,
            steps: vec![StepId::new(1)],
            created: Time::EPOCH,
            finished: None,
            manifest: Manifest::default_for(&crate::types::ProjectKey::parse("APP").unwrap()),
        };
        let json = serde_json::to_string(&run).unwrap();
        assert_eq!(serde_json::from_str::<Run>(&json).unwrap(), run);
    }
}
