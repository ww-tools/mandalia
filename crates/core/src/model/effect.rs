//! The outbox: effects the kernel asks the world to perform (spec 03 section 4).
//! Each is recorded in the same transaction as the command that wanted it, executed
//! at least once, and its result applied exactly once.

use crate::model::gate::MergePermit;
use crate::time::Time;
use crate::types::{CommitSha, EffectId, PatchId, ProjectId, ServiceId, TicketId, TreeHash};
use serde::{Deserialize, Serialize};

/// A request to move `main` from `expect_main` to `candidate`. It can be made only from a
/// [`MergePermit`], so a merge cannot be queued without a passing gate result and verdict.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeRequest {
    project: ProjectId,
    ticket: TicketId,
    candidate: CommitSha,
    expect_main: CommitSha,
    tree: TreeHash,
    patch_id: PatchId,
}

impl MergeRequest {
    /// Spends the permit.
    pub fn new(
        permit: MergePermit,
        project: ProjectId,
        ticket: TicketId,
        candidate: CommitSha,
        expect_main: CommitSha,
    ) -> MergeRequest {
        MergeRequest {
            project,
            ticket,
            candidate,
            expect_main,
            tree: permit.tree().clone(),
            patch_id: permit.patch_id().clone(),
        }
    }
    pub fn project(&self) -> &ProjectId {
        &self.project
    }
    pub fn ticket(&self) -> &TicketId {
        &self.ticket
    }
    pub fn candidate(&self) -> &CommitSha {
        &self.candidate
    }
    pub fn expect_main(&self) -> &CommitSha {
        &self.expect_main
    }
    pub fn tree(&self) -> &TreeHash {
        &self.tree
    }
    pub fn patch_id(&self) -> &PatchId {
        &self.patch_id
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusState {
    Pending,
    Success,
    Failure,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    /// Compare-and-swap of the main branch.
    ForgeMerge(MergeRequest),
    ForgeOpenChange {
        project: ProjectId,
        ticket: TicketId,
        branch: String,
        head: CommitSha,
        title: String,
    },
    /// Keeps a commit reachable, under `refs/kept/`, for a check that must fail on it.
    KeepCommit {
        project: ProjectId,
        commit: CommitSha,
    },
    ForgeCloseChange {
        project: ProjectId,
        ticket: TicketId,
        why: String,
    },
    /// A status posted for humans to read; the kernel never depends on it.
    ForgePostStatus {
        project: ProjectId,
        commit: CommitSha,
        name: String,
        state: StatusState,
        text: String,
    },
    /// Remove a ticket's workspace after the grace period; `salvage` pushes unpushed commits first.
    WorkspaceRemove {
        project: ProjectId,
        ticket: TicketId,
        salvage: bool,
    },
    ServiceStart {
        service: ServiceId,
        project: Option<ProjectId>,
        commit: Option<CommitSha>,
    },
    /// Stops the instance at `commit`, or every instance when none is named.
    ServiceStop {
        service: ServiceId,
        commit: Option<CommitSha>,
    },
    ModuleEvent {
        module: String,
        name: String,
        payload: serde_json::Value,
    },
    /// Fetch the program a runtime needs, at this version, and put it in the data folder.
    ProgramInstall { name: String, version: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectResult {
    /// The forge moved `main` to the candidate.
    Merged,
    /// `main` was no longer `expect_main`.
    BaseMoved,
    Failed(String),
    /// Any other effect succeeded.
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectState {
    Pending,
    /// Executed; the result is recorded and not yet applied to state.
    Done(EffectResult),
    /// The result has been applied. Terminal.
    Applied,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effect {
    pub id: EffectId,
    pub kind: EffectKind,
    pub state: EffectState,
    pub tries: u32,
    pub next_try: Time,
    pub created: Time,
}

impl Effect {
    pub fn pending(id: EffectId, kind: EffectKind, now: Time) -> Effect {
        Effect {
            id,
            kind,
            state: EffectState::Pending,
            tries: 0,
            next_try: now,
            created: now,
        }
    }

    pub fn is_due(&self, now: Time) -> bool {
        self.state == EffectState::Pending && self.next_try <= now
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::gate::{GateKey, GateResult, Verdict};
    use crate::output::ReviewOutput;
    use crate::types::{ConfigHash, GateId};

    fn sha(c: char) -> String {
        c.to_string().repeat(40)
    }

    #[test]
    fn a_merge_request_is_made_by_spending_a_permit() {
        let tree = TreeHash::parse(&sha('a')).unwrap();
        let patch = PatchId::parse(&sha('b')).unwrap();
        let gate = GateId::parse("tests").unwrap();
        let config = ConfigHash::of(b"c");
        let result = GateResult {
            excused: false,
            key: GateKey {
                tree: tree.clone(),
                gate: gate.clone(),
                config: config.clone(),
            },
            pass: true,
            failing_tests: vec![],
            at: Time::EPOCH,
            attempt: None,
        };
        let verdict = Verdict::from_review(
            TicketId::parse("APP-1").unwrap(),
            tree.clone(),
            patch.clone(),
            &ReviewOutput { findings: vec![] },
            None,
            Time::EPOCH,
        );
        let permit =
            MergePermit::grant(&tree, &patch, &[(gate, config)], &[&result], &verdict).unwrap();
        let request = MergeRequest::new(
            permit,
            ProjectId::parse("app").unwrap(),
            TicketId::parse("APP-1").unwrap(),
            CommitSha::parse(&sha('c')).unwrap(),
            CommitSha::parse(&sha('d')).unwrap(),
        );
        assert_eq!(request.tree(), &tree);
        let effect = Effect::pending(
            EffectId::new(1),
            EffectKind::ForgeMerge(request),
            Time::EPOCH,
        );
        assert!(effect.is_due(Time::EPOCH));
        let json = serde_json::to_string(&effect).unwrap();
        assert_eq!(serde_json::from_str::<Effect>(&json).unwrap(), effect);
    }

    #[test]
    fn every_effect_kind_round_trips() {
        let p = ProjectId::parse("app").unwrap();
        let t = TicketId::parse("APP-1").unwrap();
        let c = CommitSha::parse(&sha('e')).unwrap();
        let kinds = vec![
            EffectKind::ForgeOpenChange {
                project: p.clone(),
                ticket: t.clone(),
                branch: "t/APP-1".into(),
                head: c.clone(),
                title: "x".into(),
            },
            EffectKind::ForgeCloseChange {
                project: p.clone(),
                ticket: t.clone(),
                why: "cancelled".into(),
            },
            EffectKind::ForgePostStatus {
                project: p.clone(),
                commit: c.clone(),
                name: "check".into(),
                state: StatusState::Success,
                text: "ok".into(),
            },
            EffectKind::WorkspaceRemove {
                project: p.clone(),
                ticket: t,
                salvage: true,
            },
            EffectKind::ServiceStart {
                service: ServiceId::parse("web").unwrap(),
                project: Some(p),
                commit: Some(c),
            },
            EffectKind::ServiceStop {
                service: ServiceId::parse("web").unwrap(),
                commit: None,
            },
            EffectKind::ModuleEvent {
                module: "m".into(),
                name: "n".into(),
                payload: serde_json::json!({"a": 1}),
            },
        ];
        for kind in kinds {
            let mut effect = Effect::pending(EffectId::new(2), kind, Time::EPOCH);
            effect.state = EffectState::Done(EffectResult::Failed("boom".into()));
            let json = serde_json::to_string(&effect).unwrap();
            assert_eq!(serde_json::from_str::<Effect>(&json).unwrap(), effect);
        }
    }

    #[test]
    fn only_pending_effects_are_due() {
        let mut e = Effect::pending(
            EffectId::new(1),
            EffectKind::ServiceStop {
                service: ServiceId::parse("w").unwrap(),
                commit: None,
            },
            Time::from_millis(5),
        );
        assert!(!e.is_due(Time::from_millis(4)));
        assert!(e.is_due(Time::from_millis(5)));
        e.state = EffectState::Applied;
        assert!(!e.is_due(Time::from_millis(9)));
    }
}
