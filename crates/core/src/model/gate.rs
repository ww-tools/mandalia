//! Gate results, review verdicts, the merge permit, and the change a ticket carries
//! (spec 04 sections 4, 6, 7; L17: verdicts bind to content).

use crate::output::{Finding, ReviewOutput};
use crate::time::Time;
use crate::types::{
    AttemptId, CommitSha, ConfigHash, GateId, PatchId, TestName, TicketId, TreeHash,
};
use serde::{Deserialize, Serialize};

/// A gate result is keyed by content: the same tree is never checked twice.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GateKey {
    pub tree: TreeHash,
    pub gate: GateId,
    pub config: ConfigHash,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateResult {
    pub key: GateKey,
    pub pass: bool,
    pub failing_tests: Vec<TestName>,
    pub at: Time,
    pub attempt: Option<AttemptId>,
    /// Passed only because of quarantined tests: it stands for the merge it was seen for,
    /// and is never handed on as a known result.
    pub excused: bool,
}

/// The kernel's verdict on a review, stored against the head's tree and patch id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    /// The ticket whose change was reviewed: a verdict counts for no other.
    pub ticket: TicketId,
    pub tree: TreeHash,
    pub patch_id: PatchId,
    pub pass: bool,
    /// The findings that block (a blocking finding with evidence).
    pub blocking: Vec<Finding>,
    /// Blocking findings without evidence, counted as notes.
    pub downgraded: u32,
    pub attempt: Option<AttemptId>,
    pub at: Time,
}

impl Verdict {
    /// Pass if and only if no blocking finding remains.
    pub(crate) fn from_review(
        ticket: TicketId,
        tree: TreeHash,
        patch_id: PatchId,
        review: &ReviewOutput,
        attempt: Option<AttemptId>,
        at: Time,
    ) -> Verdict {
        let blocking: Vec<Finding> = review
            .findings
            .iter()
            .filter(|f| f.blocks())
            .cloned()
            .collect();
        let downgraded = review.findings.iter().filter(|f| f.is_downgraded()).count();
        Verdict {
            ticket,
            tree,
            patch_id,
            pass: blocking.is_empty(),
            blocking,
            downgraded: u32::try_from(downgraded).unwrap_or(u32::MAX),
            attempt,
            at,
        }
    }

    /// A verdict carries to a new head when the patch id is unchanged (only the base moved).
    pub(crate) fn carries_to(&self, patch_id: &PatchId) -> bool {
        &self.patch_id == patch_id
    }
}

/// Why no permit was granted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermitError {
    GateMissing(GateId),
    GateFailed(GateId),
    VerdictFailed,
    VerdictForAnotherPatch,
}

/// Proof that a tree may be merged: every required gate passed on this tree and a
/// passing verdict covers this patch. It is made only by [`MergePermit::grant`], is
/// not `Clone`, and cannot be deserialised, so the function that queues a merge takes
/// one by value and nothing else can stand in for it (invariant 6).
///
/// ```compile_fail
/// use domain::model::gate::MergePermit;
/// // Fields are private: a permit cannot be written out by hand.
/// let _ = MergePermit { tree: todo!(), patch_id: todo!() };
/// ```
///
/// ```compile_fail
/// use domain::model::gate::MergePermit;
/// // There is no public `new`.
/// let _ = MergePermit::new();
/// ```
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a permit exists to be spent on a merge"]
pub struct MergePermit {
    tree: TreeHash,
    patch_id: PatchId,
}

impl MergePermit {
    /// `required` is each gate of the merge stage with its current config hash;
    /// `results` are the stored results to look in.
    pub fn grant(
        tree: &TreeHash,
        patch_id: &PatchId,
        required: &[(GateId, ConfigHash)],
        results: &[&GateResult],
        verdict: &Verdict,
    ) -> Result<MergePermit, PermitError> {
        for (gate, config) in required {
            let found = results
                .iter()
                .find(|r| &r.key.tree == tree && &r.key.gate == gate && &r.key.config == config);
            match found {
                None => return Err(PermitError::GateMissing(gate.clone())),
                Some(result) if !result.pass => return Err(PermitError::GateFailed(gate.clone())),
                Some(_) => {}
            }
        }
        if !verdict.carries_to(patch_id) {
            return Err(PermitError::VerdictForAnotherPatch);
        }
        if !verdict.pass {
            return Err(PermitError::VerdictFailed);
        }
        Ok(MergePermit {
            tree: tree.clone(),
            patch_id: patch_id.clone(),
        })
    }

    pub fn tree(&self) -> &TreeHash {
        &self.tree
    }

    pub fn patch_id(&self) -> &PatchId {
        &self.patch_id
    }
}

/// A merge candidate the kernel has seen: the change on top of `base`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub base: CommitSha,
    pub commit: CommitSha,
    pub tree: TreeHash,
}

/// The branch a change ticket has once it has commits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub ticket: TicketId,
    pub branch: String,
    pub head: CommitSha,
    pub tree: TreeHash,
    pub patch_id: PatchId,
    pub base: CommitSha,
    /// `verify` passed on this head: only then may a reviewer be paid for it (L15).
    pub verified: bool,
    /// The last candidate built for it.
    pub candidate: Option<Candidate>,
    /// `verify` failed on a base that main has moved past: the next run brings the branch up
    /// to date first.
    pub behind: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::FindingKind;

    fn tree(c: char) -> TreeHash {
        TreeHash::parse(&c.to_string().repeat(40)).unwrap()
    }
    fn patch(c: char) -> PatchId {
        PatchId::parse(&c.to_string().repeat(40)).unwrap()
    }
    fn config() -> ConfigHash {
        ConfigHash::of(b"c")
    }
    fn gate() -> GateId {
        GateId::parse("tests").unwrap()
    }
    fn result(t: char, pass: bool) -> GateResult {
        GateResult {
            excused: false,
            key: GateKey {
                tree: tree(t),
                gate: gate(),
                config: config(),
            },
            pass,
            failing_tests: vec![],
            at: Time::EPOCH,
            attempt: None,
        }
    }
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
    fn verdict(findings: Vec<Finding>) -> Verdict {
        Verdict::from_review(
            TicketId::parse("APP-1").unwrap(),
            tree('a'),
            patch('c'),
            &ReviewOutput { findings },
            None,
            Time::EPOCH,
        )
    }

    #[test]
    fn the_verdict_is_computed_from_findings() {
        let v = verdict(vec![
            finding(true, "ran x"),
            finding(true, ""),
            finding(false, ""),
        ]);
        assert!(!v.pass);
        assert_eq!(v.blocking.len(), 1);
        assert_eq!(v.downgraded, 1);
        let v = verdict(vec![finding(true, " "), finding(false, "e")]);
        assert!(v.pass);
        assert_eq!(v.downgraded, 1);
        assert!(verdict(vec![]).pass);
    }

    #[test]
    fn inv6_a_permit_needs_passing_gates_and_a_passing_verdict() {
        let ok = result('a', true);
        let required = [(gate(), config())];
        let pass = verdict(vec![]);
        let permit = MergePermit::grant(&tree('a'), &patch('c'), &required, &[&ok], &pass).unwrap();
        assert_eq!(permit.tree(), &tree('a'));
        assert_eq!(permit.patch_id(), &patch('c'));
        // A result for another tree, a failed one, a different config: none count.
        assert_eq!(
            MergePermit::grant(&tree('b'), &patch('c'), &required, &[&ok], &pass),
            Err(PermitError::GateMissing(gate()))
        );
        let failed = result('a', false);
        assert_eq!(
            MergePermit::grant(&tree('a'), &patch('c'), &required, &[&failed], &pass),
            Err(PermitError::GateFailed(gate()))
        );
        let other = [(gate(), ConfigHash::of(b"other"))];
        assert!(MergePermit::grant(&tree('a'), &patch('c'), &other, &[&ok], &pass).is_err());
        // The verdict must pass and cover this patch.
        let blocked = verdict(vec![finding(true, "e")]);
        assert_eq!(
            MergePermit::grant(&tree('a'), &patch('c'), &required, &[&ok], &blocked),
            Err(PermitError::VerdictFailed)
        );
        assert_eq!(
            MergePermit::grant(&tree('a'), &patch('d'), &required, &[&ok], &pass),
            Err(PermitError::VerdictForAnotherPatch)
        );
    }

    #[test]
    fn a_verdict_carries_when_only_the_base_moved() {
        let v = verdict(vec![]);
        assert!(v.carries_to(&patch('c')));
        assert!(!v.carries_to(&patch('d')));
        // The verdict was for tree a; the new head has tree b with the same patch.
        let ok = result('b', true);
        let required = [(gate(), config())];
        assert!(MergePermit::grant(&tree('b'), &patch('c'), &required, &[&ok], &v).is_ok());
    }

    #[test]
    fn a_project_with_no_gates_still_needs_a_verdict() {
        let pass = verdict(vec![]);
        assert!(MergePermit::grant(&tree('a'), &patch('c'), &[], &[], &pass).is_ok());
        let blocked = verdict(vec![finding(true, "e")]);
        assert!(MergePermit::grant(&tree('a'), &patch('c'), &[], &[], &blocked).is_err());
    }

    #[test]
    fn results_and_verdicts_round_trip() {
        let r = result('a', true);
        assert_eq!(
            serde_json::from_str::<GateResult>(&serde_json::to_string(&r).unwrap()).unwrap(),
            r
        );
        let v = verdict(vec![finding(true, "e")]);
        assert_eq!(
            serde_json::from_str::<Verdict>(&serde_json::to_string(&v).unwrap()).unwrap(),
            v
        );
    }
}
