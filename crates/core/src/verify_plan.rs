//! The pure driver for `verify` and for the merge candidate's gate stage (spec 04
//! sections 2 and 4, L15, L17, L18). A runner asks `next_job()` what to do, does it, and
//! `record()`s the raw result; when the plan says `Done` it reports the facts. The kernel
//! then calls `classify` on them. The simulation's fake runner and the real runner use
//! the same driver, so the sorting of a failure is decided in one place, here.
//!
//! The plan is a function of its recorded facts: `next_job()` looks at what has been
//! recorded and says what is missing. It holds no other state, so a plan can be
//! rebuilt from `(input, facts)` after a crash.
//!
//! Order: the diff (cheap; an empty diff stops everything), the gates by stage, the
//! command and test criteria, then the mechanical checks (new tests fail on the base,
//! changed-line coverage). The plan stops at the first failing gate or criterion.

use crate::command::Head;
use crate::manifest::{Gate, Manifest};
use crate::model::attempt::WorkDetail;
use crate::output::Criterion;
use crate::types::{ConfigHash, GateId, GateStage, TestName};
use serde::{Deserialize, Serialize};

/// Which commit a job runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Head,
    Base,
}

/// A gate with the hash that keys its results.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateDef {
    pub gate: Gate,
    pub config: ConfigHash,
}

/// What one run of a gate showed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateRun {
    pub pass: bool,
    pub failing_tests: Vec<TestName>,
    /// True when this was a stored result, not a fresh run (L17).
    pub reused: bool,
}

/// A stored result the plan may reuse instead of running the job again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownGate {
    pub gate: GateId,
    pub config: ConfigHash,
    pub on: Side,
    pub run: GateRun,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyFlags {
    /// New or changed tests must fail on the base (L15).
    pub new_tests_must_fail_on_base: bool,
    /// Changed-line coverage must reach this percent, when enabled.
    pub min_coverage: Option<u32>,
    /// A repair of a broken base: a gate that fails on the head is its own to fix, so the
    /// base is not asked.
    pub repair: bool,
    /// Where the coverage report is written, as the manifest names it.
    pub lcov: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyInput {
    /// Gates in the order to run them.
    pub gates: Vec<GateDef>,
    /// The ticket's criteria; the plan runs the command and test ones.
    pub criteria: Vec<Criterion>,
    pub flags: VerifyFlags,
    pub known: Vec<KnownGate>,
}

impl VerifyInput {
    /// The gates of `stages` in order, with the manifest's flags. `mechanical` is false
    /// for the merge candidate, which only runs gates.
    pub fn new(
        manifest: &Manifest,
        stages: &[GateStage],
        criteria: Vec<Criterion>,
        known: Vec<KnownGate>,
        mechanical: bool,
    ) -> VerifyInput {
        let gates = stages
            .iter()
            .flat_map(|stage| manifest.stage_gates(*stage))
            .map(|gate| GateDef {
                gate: gate.clone(),
                config: gate.config_hash(&manifest.env),
            })
            .collect();
        let coverage = &manifest.verify.coverage;
        VerifyInput {
            gates,
            criteria,
            flags: VerifyFlags {
                new_tests_must_fail_on_base: mechanical
                    && manifest.verify.new_tests_must_fail_on_base,
                min_coverage: (mechanical && coverage.enabled).then_some(coverage.min_percent),
                repair: false,
                lcov: coverage.lcov.clone(),
            },
            known,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateJob {
    pub gate: Gate,
    pub on: Side,
    /// A rerun or a base run on its own, not as part of the stage.
    pub alone: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionJob {
    /// Position in the ticket's criteria.
    pub index: usize,
    pub criterion: Criterion,
    pub on: Side,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MechanicalJob {
    /// Diff head against base: `pass` is "the diff is not empty", and the result lists the
    /// tests the change added or changed.
    Diff,
    /// Run these tests on the base with only the change's test files applied: `failing_tests`
    /// lists the ones that failed there.
    NewTestsOnBase { tests: Vec<TestName> },
    /// Changed-line coverage from the gates' reports: `coverage_percent`.
    Coverage,
    /// Run this gate on the base and say which of these tests it reports at all:
    /// `found_tests`. A test that is not on the base is not flaky there.
    TestsOnBase {
        gate: Box<Gate>,
        tests: Vec<TestName>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Job {
    Gate(GateJob),
    Criterion(CriterionJob),
    Mechanical(MechanicalJob),
}

/// The raw result of one job.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobResult {
    pub pass: bool,
    pub failing_tests: Vec<TestName>,
    pub new_or_changed_tests: Vec<TestName>,
    pub coverage_percent: Option<u32>,
    pub found_tests: Vec<TestName>,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffFacts {
    pub empty: bool,
    pub changed_tests: Vec<TestName>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateFacts {
    pub gate: GateId,
    pub first: GateRun,
    /// The failing gate rerun alone on the head.
    pub rerun: Option<GateRun>,
    /// The gate on the base, when it failed twice.
    pub base: Option<GateRun>,
    /// Which of the failing tests the base has, when the rerun passed.
    pub on_base: Option<Vec<TestName>>,
    /// It passes only because what failed is quarantined: true for this report, and never
    /// reused for another.
    pub excused: bool,
}

/// How a branch that was behind main was brought up to date before it was checked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BaseUpdate {
    /// Main does not fit into the branch.
    Conflict,
    /// The branch holds main now; this is it.
    Merged(Head),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionFacts {
    pub index: usize,
    pub on_head: Option<JobFacts>,
    pub on_base: Option<JobFacts>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobFacts {
    pub pass: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTestsFacts {
    pub tests: Vec<TestName>,
    /// The ones that failed on the base, as they must.
    pub failing_on_base: Vec<TestName>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageFacts {
    pub percent: u32,
    pub min: u32,
}

/// Everything a runner saw: the report it sends the kernel.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyFacts {
    pub diff: Option<DiffFacts>,
    pub gates: Vec<GateFacts>,
    pub criteria: Vec<CriterionFacts>,
    pub new_tests: Option<NewTestsFacts>,
    pub coverage: Option<CoverageFacts>,
    pub update: Option<BaseUpdate>,
}

impl VerifyFacts {
    /// A gate that failed only on quarantined tests passes (spec 04 section 4: a flaky test
    /// with a ticket open is quarantined until the ticket closes). A test the change itself
    /// added or changed is never excused: it is the change's own.
    pub(crate) fn excuse(&mut self, quarantined: &[TestName]) {
        let own: Vec<TestName> = self
            .diff
            .as_ref()
            .map(|d| d.changed_tests.clone())
            .unwrap_or_default();
        for gate in &mut self.gates {
            let run = &mut gate.first;
            let only_quarantined = !run.failing_tests.is_empty()
                && run
                    .failing_tests
                    .iter()
                    .all(|t| quarantined.contains(t) && !own.contains(t));
            if !run.pass && only_quarantined {
                run.pass = true;
                run.failing_tests.clear();
                gate.rerun = None;
                gate.excused = true;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    Run(Job),
    Done(VerifyFacts),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyPlan {
    input: VerifyInput,
    facts: VerifyFacts,
}

/// Where the walk over the gates or criteria stands.
enum Walk {
    /// Everything so far passed; go on.
    Passed,
    Run(Job),
    /// A failure that ends the plan.
    Stop,
}

impl VerifyPlan {
    pub fn new(input: VerifyInput) -> VerifyPlan {
        VerifyPlan {
            input,
            facts: VerifyFacts::default(),
        }
    }

    /// Rebuild a plan from facts recorded before a restart.
    pub fn resume(input: VerifyInput, facts: VerifyFacts) -> VerifyPlan {
        VerifyPlan { input, facts }
    }

    pub fn facts(&self) -> &VerifyFacts {
        &self.facts
    }

    /// What to do next. Asking twice without recording gives the same answer.
    pub fn next_job(&mut self) -> Next {
        match self.walk() {
            Some(job) => Next::Run(job),
            None => Next::Done(self.facts.clone()),
        }
    }

    fn walk(&mut self) -> Option<Job> {
        let changed = match &self.facts.diff {
            None => return Some(Job::Mechanical(MechanicalJob::Diff)),
            Some(diff) if diff.empty => return None,
            Some(diff) => diff.changed_tests.clone(),
        };
        for def in self.input.gates.clone() {
            match self.walk_gate(&def, &changed) {
                Walk::Passed => {}
                Walk::Run(job) => return Some(job),
                Walk::Stop => return None,
            }
        }
        for (index, criterion) in self.input.criteria.clone().into_iter().enumerate() {
            match self.walk_criterion(index, &criterion) {
                Walk::Passed => {}
                Walk::Run(job) => return Some(job),
                Walk::Stop => return None,
            }
        }
        self.walk_mechanical(&changed)
    }

    fn known(&self, def: &GateDef, on: Side) -> Option<GateRun> {
        self.input
            .known
            .iter()
            .find(|k| k.gate == def.gate.id && k.config == def.config && k.on == on)
            .map(|k| GateRun {
                reused: true,
                ..k.run.clone()
            })
    }

    fn walk_gate(&mut self, def: &GateDef, changed: &[TestName]) -> Walk {
        let job = |on, alone| {
            Walk::Run(Job::Gate(GateJob {
                gate: def.gate.clone(),
                on,
                alone,
            }))
        };
        let at = self.facts.gates.iter().position(|g| g.gate == def.gate.id);
        let Some(at) = at else {
            return match self.known(def, Side::Head) {
                Some(first) => {
                    self.facts.gates.push(GateFacts {
                        gate: def.gate.id.clone(),
                        first,
                        rerun: None,
                        base: None,
                        on_base: None,
                        excused: false,
                    });
                    self.walk_gate(def, changed)
                }
                None => job(Side::Head, false),
            };
        };
        let facts = self.facts.gates[at].clone();
        if facts.first.pass {
            return Walk::Passed;
        }
        // A test the change added or changed is the change's own to fix: no sorting.
        if facts
            .first
            .failing_tests
            .iter()
            .any(|t| changed.contains(t))
        {
            return Walk::Stop;
        }
        let Some(rerun) = facts.rerun else {
            // A stored failure stood on a second run when it was stored.
            if facts.first.reused {
                self.facts.gates[at].rerun = Some(facts.first);
                return self.walk_gate(def, changed);
            }
            return job(Side::Head, true);
        };
        if rerun.pass && facts.on_base.is_none() && !facts.first.failing_tests.is_empty() {
            return Walk::Run(Job::Mechanical(MechanicalJob::TestsOnBase {
                gate: Box::new(def.gate.clone()),
                tests: facts.first.failing_tests,
            }));
        }
        if rerun.pass || facts.base.is_some() || self.input.flags.repair {
            return Walk::Stop;
        }
        match self.known(def, Side::Base) {
            Some(base) => {
                self.facts.gates[at].base = Some(base);
                Walk::Stop
            }
            None => job(Side::Base, true),
        }
    }

    fn walk_criterion(&mut self, index: usize, criterion: &Criterion) -> Walk {
        let job = |on| {
            Walk::Run(Job::Criterion(CriterionJob {
                index,
                criterion: criterion.clone(),
                on,
            }))
        };
        let facts = self.facts.criteria.iter().find(|c| c.index == index);
        let (head, base) = facts.map_or((None, None), |c| (c.on_head.clone(), c.on_base.clone()));
        match criterion {
            Criterion::Command { .. } => match head {
                None => job(Side::Head),
                Some(h) if h.pass => Walk::Passed,
                Some(_) => Walk::Stop,
            },
            // A test criterion must exist, pass on the head and fail on the base.
            Criterion::Test { .. } => match (head, base) {
                (None, _) => job(Side::Head),
                (Some(h), _) if !h.pass => Walk::Stop,
                (Some(_), None) => job(Side::Base),
                (Some(_), Some(b)) if b.pass => Walk::Stop,
                (Some(_), Some(_)) => Walk::Passed,
            },
            Criterion::Artifact { .. } | Criterion::Judgement { .. } => Walk::Passed,
        }
    }

    fn walk_mechanical(&self, changed: &[TestName]) -> Option<Job> {
        if self.input.flags.new_tests_must_fail_on_base && !changed.is_empty() {
            match &self.facts.new_tests {
                None => {
                    return Some(Job::Mechanical(MechanicalJob::NewTestsOnBase {
                        tests: changed.to_vec(),
                    }));
                }
                Some(n) if n.tests.iter().any(|t| !n.failing_on_base.contains(t)) => return None,
                Some(_) => {}
            }
        }
        if self.input.flags.min_coverage.is_some() && self.facts.coverage.is_none() {
            return Some(Job::Mechanical(MechanicalJob::Coverage));
        }
        None
    }

    /// Record the raw result of a job the plan asked for.
    pub fn record(&mut self, job: &Job, result: JobResult) {
        match job {
            Job::Mechanical(MechanicalJob::Diff) => {
                let mut changed = result.new_or_changed_tests;
                changed.sort();
                changed.dedup();
                self.facts.diff = Some(DiffFacts {
                    empty: !result.pass,
                    changed_tests: changed,
                });
            }
            Job::Mechanical(MechanicalJob::NewTestsOnBase { tests }) => {
                self.facts.new_tests = Some(NewTestsFacts {
                    tests: tests.clone(),
                    failing_on_base: result.failing_tests,
                });
            }
            Job::Mechanical(MechanicalJob::Coverage) => {
                let min = self.input.flags.min_coverage.unwrap_or(0);
                self.facts.coverage = Some(CoverageFacts {
                    percent: result.coverage_percent.unwrap_or(0),
                    min,
                });
            }
            Job::Mechanical(MechanicalJob::TestsOnBase { gate, .. }) => {
                if let Some(g) = self.facts.gates.iter_mut().find(|g| g.gate == gate.id) {
                    g.on_base = Some(result.found_tests);
                }
            }
            Job::Gate(gate_job) => self.record_gate(gate_job, result),
            Job::Criterion(c) => {
                let at = match self.facts.criteria.iter().position(|f| f.index == c.index) {
                    Some(at) => at,
                    None => {
                        self.facts.criteria.push(CriterionFacts {
                            index: c.index,
                            on_head: None,
                            on_base: None,
                        });
                        self.facts.criteria.len() - 1
                    }
                };
                let seen = Some(JobFacts {
                    pass: result.pass,
                    detail: result.detail,
                });
                match c.on {
                    Side::Head => self.facts.criteria[at].on_head = seen,
                    Side::Base => self.facts.criteria[at].on_base = seen,
                }
            }
        }
    }

    fn record_gate(&mut self, job: &GateJob, result: JobResult) {
        let run = GateRun {
            pass: result.pass,
            failing_tests: result.failing_tests,
            reused: false,
        };
        let id = &job.gate.id;
        match (job.on, job.alone) {
            (Side::Head, false) => {
                self.facts.gates.retain(|g| &g.gate != id);
                self.facts.gates.push(GateFacts {
                    gate: id.clone(),
                    first: run,
                    rerun: None,
                    base: None,
                    on_base: None,
                    excused: false,
                });
            }
            (Side::Head, true) => {
                if let Some(g) = self.facts.gates.iter_mut().find(|g| &g.gate == id) {
                    g.rerun = Some(run);
                }
            }
            (Side::Base, _) => {
                if let Some(g) = self.facts.gates.iter_mut().find(|g| &g.gate == id) {
                    g.base = Some(run);
                }
            }
        }
    }
}

/// What the facts mean.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifyClass {
    Pass,
    /// Failed, then passed alone. `tests` are the ones that failed the first time, none of
    /// them added or changed by the change: each gets a sighting in the flake registry.
    Flaky {
        gate: GateId,
        tests: Vec<TestName>,
    },
    /// Failed twice and fails on the base too.
    BaseBroken {
        gate: GateId,
        tests: Vec<TestName>,
    },
    /// The change's own failure, with plain reasons to hand back as findings.
    Work {
        detail: WorkDetail,
        findings: Vec<String>,
    },
}

fn work(detail: WorkDetail, finding: String) -> VerifyClass {
    VerifyClass::Work {
        detail,
        findings: vec![finding],
    }
}

fn names(tests: &[TestName]) -> String {
    tests
        .iter()
        .map(TestName::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Sort a finished verification (spec 04 section 4, L18). A test added or changed by the
/// change is never classed flaky or base-broken.
pub fn classify(facts: &VerifyFacts) -> VerifyClass {
    let Some(diff) = &facts.diff else {
        return work(
            WorkDetail::NoResult,
            "verification did not finish".to_string(),
        );
    };
    if diff.empty {
        return work(
            WorkDetail::NoResult,
            "the change is empty: nothing differs from the base".to_string(),
        );
    }
    if let Some(failed) = facts.gates.iter().find(|g| !g.first.pass) {
        return classify_gate(failed, &diff.changed_tests);
    }
    for criterion in &facts.criteria {
        if let Some(head) = &criterion.on_head
            && !head.pass
        {
            return work(
                WorkDetail::CriteriaUnmet,
                format!(
                    "criterion {} does not pass: {}",
                    criterion.index + 1,
                    head.detail
                ),
            );
        }
        if let Some(base) = &criterion.on_base
            && base.pass
        {
            return work(
                WorkDetail::CriteriaUnmet,
                format!(
                    "criterion {}: its test already passes on the base, so it proves nothing",
                    criterion.index + 1
                ),
            );
        }
    }
    if let Some(new) = &facts.new_tests {
        let passing: Vec<TestName> = new
            .tests
            .iter()
            .filter(|t| !new.failing_on_base.contains(t))
            .cloned()
            .collect();
        if !passing.is_empty() {
            return work(
                WorkDetail::CriteriaUnmet,
                format!(
                    "new tests that do not fail on the base: {}",
                    names(&passing)
                ),
            );
        }
    }
    if let Some(cov) = &facts.coverage
        && cov.percent < cov.min
    {
        return work(
            WorkDetail::CriteriaUnmet,
            format!(
                "changed-line coverage is {}%, the minimum is {}%",
                cov.percent, cov.min
            ),
        );
    }
    VerifyClass::Pass
}

fn classify_gate(failed: &GateFacts, changed: &[TestName]) -> VerifyClass {
    let gate = &failed.gate;
    let own: Vec<TestName> = failed
        .first
        .failing_tests
        .iter()
        .filter(|t| changed.contains(t))
        .cloned()
        .collect();
    if !own.is_empty() {
        return work(
            WorkDetail::GateFailed,
            format!(
                "gate {gate} failed on tests this change added or changed: {}",
                names(&own)
            ),
        );
    }
    let plain = || {
        work(
            WorkDetail::GateFailed,
            format!("gate {gate} failed: {}", names(&failed.first.failing_tests)),
        )
    };
    let Some(rerun) = &failed.rerun else {
        return plain();
    };
    if rerun.pass {
        // Only a test the base has can be flaky there; the rest is the change's own.
        let mut tests = failed.first.failing_tests.clone();
        if let Some(found) = &failed.on_base {
            tests.retain(|t| found.contains(t));
            if tests.is_empty() && !failed.first.failing_tests.is_empty() {
                return plain();
            }
        }
        return VerifyClass::Flaky {
            gate: gate.clone(),
            tests,
        };
    }
    let Some(base) = &failed.base else {
        return plain();
    };
    if base.pass {
        return plain();
    }
    // The base is red too. If the change also fails something the base does not, that part is its own.
    let own_failures = !rerun.failing_tests.is_empty()
        && !base.failing_tests.is_empty()
        && rerun
            .failing_tests
            .iter()
            .any(|t| !base.failing_tests.contains(t));
    if own_failures {
        return plain();
    }
    VerifyClass::BaseBroken {
        gate: gate.clone(),
        tests: base.failing_tests.clone(),
    }
}

#[cfg(test)]
mod tests {
    // A test script answers the jobs it cares about and passes the rest.
    #![allow(clippy::wildcard_enum_match_arm)]

    use super::*;
    use crate::manifest::{GateNetwork, Manifest};
    use crate::time::Span;

    fn test(name: &str) -> TestName {
        TestName::parse(name).unwrap()
    }

    fn gate(id: &str, stage: GateStage) -> Gate {
        Gate {
            id: GateId::parse(id).unwrap(),
            stage,
            run: format!("run {id}"),
            timeout: Span::from_minutes(20),
            junit: None,
            network: GateNetwork::None,
        }
    }

    fn input(gates: Vec<Gate>, criteria: Vec<Criterion>) -> VerifyInput {
        VerifyInput {
            gates: gates
                .into_iter()
                .map(|g| GateDef {
                    config: ConfigHash::of(g.run.as_bytes()),
                    gate: g,
                })
                .collect(),
            criteria,
            flags: VerifyFlags {
                new_tests_must_fail_on_base: true,
                min_coverage: None,
                repair: false,
                lcov: "coverage/lcov.info".to_string(),
            },
            known: vec![],
        }
    }

    fn pass() -> JobResult {
        JobResult {
            pass: true,
            ..JobResult::default()
        }
    }
    fn fail(tests: &[&str]) -> JobResult {
        JobResult {
            pass: false,
            failing_tests: tests.iter().map(|t| test(t)).collect(),
            ..JobResult::default()
        }
    }
    fn diff(changed: &[&str]) -> JobResult {
        JobResult {
            pass: true,
            new_or_changed_tests: changed.iter().map(|t| test(t)).collect(),
            ..JobResult::default()
        }
    }

    /// Drive a plan to the end with a script, returning the jobs asked for and the facts.
    fn drive(
        input: VerifyInput,
        mut script: impl FnMut(&Job) -> JobResult,
    ) -> (Vec<Job>, VerifyFacts) {
        let mut plan = VerifyPlan::new(input);
        let mut asked = Vec::new();
        for _ in 0..50 {
            match plan.next_job() {
                Next::Done(facts) => return (asked, facts),
                Next::Run(job) => {
                    let result = script(&job);
                    plan.record(&job, result);
                    asked.push(job);
                }
            }
        }
        panic!("the plan did not finish: {asked:?}");
    }

    fn gate_job(job: &Job) -> Option<(&str, Side, bool)> {
        match job {
            Job::Gate(g) => Some((g.gate.id.as_str(), g.on, g.alone)),
            Job::Criterion(_) | Job::Mechanical(_) => None,
        }
    }

    fn two_gates() -> VerifyInput {
        input(
            vec![
                gate("types", GateStage::Fast),
                gate("tests", GateStage::Full),
            ],
            vec![],
        )
    }

    #[test]
    fn all_pass() {
        let (asked, facts) = drive(two_gates(), |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            _ => pass(),
        });
        assert_eq!(asked.len(), 3);
        assert_eq!(classify(&facts), VerifyClass::Pass);
    }

    #[test]
    fn a_fast_gate_fails_and_the_full_stage_is_not_run() {
        let (asked, facts) = drive(two_gates(), |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            Job::Gate(g) if g.gate.id.as_str() == "types" && g.on == Side::Head => fail(&["a::t"]),
            Job::Gate(_) => fail(&["a::t"]),
            _ => pass(),
        });
        assert!(
            asked
                .iter()
                .filter_map(gate_job)
                .all(|(id, _, _)| id == "types")
        );
        assert!(matches!(classify(&facts), VerifyClass::BaseBroken { .. }));
    }

    #[test]
    fn a_fast_gate_that_fails_for_good_stops_before_full() {
        let (asked, facts) = drive(two_gates(), |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            Job::Gate(g) if g.on == Side::Base => pass(),
            Job::Gate(g) if g.gate.id.as_str() == "types" => fail(&["x"]),
            _ => pass(),
        });
        let seen: Vec<_> = asked.iter().filter_map(gate_job).collect();
        assert_eq!(
            seen,
            vec![
                ("types", Side::Head, false),
                ("types", Side::Head, true),
                ("types", Side::Base, true)
            ]
        );
        assert!(matches!(
            classify(&facts),
            VerifyClass::Work {
                detail: WorkDetail::GateFailed,
                ..
            }
        ));
    }

    #[test]
    fn l18_fail_then_pass_alone_is_flaky_with_sightings_for_existing_tests() {
        let mut runs = 0;
        let (asked, facts) = drive(two_gates(), |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&["brand::new"]),
            Job::Gate(g) if g.gate.id.as_str() == "tests" => {
                runs += 1;
                if runs == 1 {
                    fail(&["old::flaky"])
                } else {
                    pass()
                }
            }
            Job::Mechanical(MechanicalJob::TestsOnBase { tests, .. }) => JobResult {
                found_tests: tests.clone(),
                ..pass()
            },
            _ => pass(),
        });
        // The rerun passed, so the base was asked only which tests it has.
        assert!(
            !asked
                .iter()
                .filter_map(gate_job)
                .any(|(_, side, _)| side == Side::Base)
        );
        assert_eq!(
            classify(&facts),
            VerifyClass::Flaky {
                gate: GateId::parse("tests").unwrap(),
                tests: vec![test("old::flaky")]
            }
        );
    }

    #[test]
    fn l18_fail_twice_then_fail_on_the_base_is_base_broken() {
        let (_, facts) = drive(two_gates(), |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            Job::Gate(g) if g.gate.id.as_str() == "tests" => fail(&["old::t"]),
            _ => pass(),
        });
        assert_eq!(
            classify(&facts),
            VerifyClass::BaseBroken {
                gate: GateId::parse("tests").unwrap(),
                tests: vec![test("old::t")]
            }
        );
    }

    #[test]
    fn l18_fail_twice_then_pass_on_the_base_is_work() {
        let (_, facts) = drive(two_gates(), |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            Job::Gate(g) if g.gate.id.as_str() == "tests" && g.on == Side::Head => {
                fail(&["old::t"])
            }
            _ => pass(),
        });
        assert!(matches!(
            classify(&facts),
            VerifyClass::Work {
                detail: WorkDetail::GateFailed,
                ..
            }
        ));
    }

    #[test]
    fn a_known_base_result_is_reused_and_not_rerun() {
        let mut inp = two_gates();
        let tests_gate = inp.gates[1].clone();
        inp.known.push(KnownGate {
            gate: tests_gate.gate.id.clone(),
            config: tests_gate.config.clone(),
            on: Side::Base,
            run: GateRun {
                pass: false,
                failing_tests: vec![test("old::t")],
                reused: false,
            },
        });
        let (asked, facts) = drive(inp, |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            Job::Gate(g) if g.gate.id.as_str() == "tests" => fail(&["old::t"]),
            _ => pass(),
        });
        assert!(
            !asked
                .iter()
                .filter_map(gate_job)
                .any(|(_, side, _)| side == Side::Base)
        );
        assert!(facts.gates[1].base.as_ref().unwrap().reused);
        assert!(matches!(classify(&facts), VerifyClass::BaseBroken { .. }));
    }

    #[test]
    fn l17_a_known_head_result_is_not_run_again() {
        let mut inp = two_gates();
        let types_gate = inp.gates[0].clone();
        inp.known.push(KnownGate {
            gate: types_gate.gate.id.clone(),
            config: types_gate.config,
            on: Side::Head,
            run: GateRun {
                pass: true,
                failing_tests: vec![],
                reused: false,
            },
        });
        let (asked, _) = drive(inp, |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            _ => pass(),
        });
        assert!(
            !asked
                .iter()
                .filter_map(gate_job)
                .any(|(id, _, _)| id == "types")
        );
    }

    #[test]
    fn a_known_result_for_another_config_is_ignored() {
        let mut inp = two_gates();
        inp.known.push(KnownGate {
            gate: inp.gates[0].gate.id.clone(),
            config: ConfigHash::of(b"older definition"),
            on: Side::Head,
            run: GateRun {
                pass: true,
                failing_tests: vec![],
                reused: false,
            },
        });
        let (asked, _) = drive(inp, |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            _ => pass(),
        });
        assert!(
            asked
                .iter()
                .filter_map(gate_job)
                .any(|(id, _, _)| id == "types")
        );
    }

    #[test]
    fn r08_a_new_test_that_fails_intermittently_is_work_not_flaky() {
        // The change adds `new::t`; it fails once and would pass on a rerun.
        let (asked, facts) = drive(two_gates(), |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&["new::t"]),
            Job::Gate(g) if g.gate.id.as_str() == "tests" => fail(&["new::t"]),
            _ => pass(),
        });
        // No rerun was spent on it, and nothing could be added to the flake registry.
        assert_eq!(
            asked
                .iter()
                .filter_map(gate_job)
                .filter(|(id, _, _)| *id == "tests")
                .count(),
            1
        );
        match classify(&facts) {
            VerifyClass::Work {
                detail: WorkDetail::GateFailed,
                findings,
            } => assert!(findings[0].contains("new::t")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn l18_a_changed_test_is_never_base_broken() {
        // Even if every run, base included, fails it.
        let facts = VerifyFacts {
            diff: Some(DiffFacts {
                empty: false,
                changed_tests: vec![test("edited::t")],
            }),
            gates: vec![GateFacts {
                gate: GateId::parse("tests").unwrap(),
                first: GateRun {
                    pass: false,
                    failing_tests: vec![test("edited::t")],
                    reused: false,
                },
                rerun: Some(GateRun {
                    pass: false,
                    failing_tests: vec![test("edited::t")],
                    reused: false,
                }),
                base: Some(GateRun {
                    pass: false,
                    failing_tests: vec![test("edited::t")],
                    reused: false,
                }),
                on_base: None,
                excused: false,
            }],
            ..VerifyFacts::default()
        };
        assert!(matches!(
            classify(&facts),
            VerifyClass::Work {
                detail: WorkDetail::GateFailed,
                ..
            }
        ));
    }

    #[test]
    fn l18_a_failure_the_base_does_not_share_is_the_changes_own() {
        let run = |tests: &[&str]| GateRun {
            pass: false,
            failing_tests: tests.iter().map(|t| test(t)).collect(),
            reused: false,
        };
        let facts = VerifyFacts {
            diff: Some(DiffFacts {
                empty: false,
                changed_tests: vec![],
            }),
            gates: vec![GateFacts {
                gate: GateId::parse("tests").unwrap(),
                first: run(&["a", "b"]),
                rerun: Some(run(&["a", "b"])),
                base: Some(run(&["a"])),
                on_base: None,
                excused: false,
            }],
            ..VerifyFacts::default()
        };
        assert!(matches!(classify(&facts), VerifyClass::Work { .. }));
    }

    #[test]
    fn an_empty_diff_stops_at_once() {
        let (asked, facts) = drive(two_gates(), |_| JobResult {
            pass: false,
            ..JobResult::default()
        });
        assert_eq!(asked.len(), 1);
        match classify(&facts) {
            VerifyClass::Work {
                detail: WorkDetail::NoResult,
                ..
            } => {}
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn criteria_run_after_the_gates_and_a_test_must_fail_on_the_base() {
        let criteria = vec![
            Criterion::Command {
                run: "check".into(),
                says: "s".into(),
            },
            Criterion::Test {
                selector: "t::new".into(),
                says: "s".into(),
                fails_on: None,
            },
            Criterion::Judgement { text: "j".into() },
        ];
        let inp = input(vec![gate("tests", GateStage::Full)], criteria.clone());
        let (asked, facts) = drive(inp.clone(), |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            Job::Criterion(c) if c.on == Side::Base => fail(&[]),
            _ => pass(),
        });
        let kinds: Vec<String> = asked
            .iter()
            .map(|j| match j {
                Job::Gate(_) => "gate".to_string(),
                Job::Criterion(c) => format!("criterion{}{:?}", c.index, c.on),
                Job::Mechanical(_) => "mech".to_string(),
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                "mech",
                "gate",
                "criterion0Head",
                "criterion1Head",
                "criterion1Base"
            ]
        );
        assert_eq!(classify(&facts), VerifyClass::Pass);
        // A test that already passes on the base proves nothing.
        let (_, facts) = drive(inp, |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            _ => pass(),
        });
        assert!(matches!(
            classify(&facts),
            VerifyClass::Work {
                detail: WorkDetail::CriteriaUnmet,
                ..
            }
        ));
    }

    #[test]
    fn a_failing_command_criterion_is_unmet() {
        let inp = input(
            vec![],
            vec![Criterion::Command {
                run: "check".into(),
                says: "s".into(),
            }],
        );
        let (_, facts) = drive(inp, |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            _ => JobResult {
                pass: false,
                detail: "exit 1".into(),
                ..JobResult::default()
            },
        });
        match classify(&facts) {
            VerifyClass::Work {
                detail: WorkDetail::CriteriaUnmet,
                findings,
            } => assert!(findings[0].contains("exit 1")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn l15_a_new_test_that_does_not_fail_on_the_base_is_refused() {
        let inp = input(vec![], vec![]);
        let (asked, facts) = drive(inp.clone(), |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&["new::a", "new::b"]),
            Job::Mechanical(MechanicalJob::NewTestsOnBase { .. }) => fail(&["new::a"]),
            _ => pass(),
        });
        assert_eq!(asked.len(), 2);
        match classify(&facts) {
            VerifyClass::Work { findings, .. } => {
                assert!(findings[0].contains("new::b") && !findings[0].contains("new::a"))
            }
            other => panic!("{other:?}"),
        }
        // Switched off, the check is not asked for.
        let mut off = inp;
        off.flags.new_tests_must_fail_on_base = false;
        let (asked, facts) = drive(off, |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&["new::a"]),
            _ => pass(),
        });
        assert_eq!(asked.len(), 1);
        assert_eq!(classify(&facts), VerifyClass::Pass);
    }

    #[test]
    fn changed_line_coverage_below_the_minimum_is_unmet_when_enabled() {
        let mut inp = input(vec![], vec![]);
        inp.flags.min_coverage = Some(80);
        let run = |percent| {
            drive(inp.clone(), move |job| match job {
                Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
                Job::Mechanical(MechanicalJob::Coverage) => JobResult {
                    pass: true,
                    coverage_percent: Some(percent),
                    ..JobResult::default()
                },
                _ => pass(),
            })
            .1
        };
        assert_eq!(classify(&run(80)), VerifyClass::Pass);
        match classify(&run(79)) {
            VerifyClass::Work {
                detail: WorkDetail::CriteriaUnmet,
                findings,
            } => assert!(findings[0].contains("79%")),
            other => panic!("{other:?}"),
        }
        // Disabled: never asked.
        inp.flags.min_coverage = None;
        let (asked, _) = drive(inp, |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            _ => pass(),
        });
        assert_eq!(asked.len(), 1);
    }

    #[test]
    fn asking_twice_gives_the_same_answer_and_a_plan_can_resume() {
        let mut plan = VerifyPlan::new(two_gates());
        let first = plan.next_job();
        assert_eq!(plan.next_job(), first);
        let Next::Run(job) = first else { panic!() };
        plan.record(&job, diff(&[]));
        let mut resumed = VerifyPlan::resume(two_gates(), plan.facts().clone());
        assert_eq!(resumed.next_job(), plan.next_job());
    }

    #[test]
    fn the_input_comes_from_the_manifest_in_stage_order() {
        let m = Manifest::parse(crate::manifest::tests::EXAMPLE).unwrap();
        let verify = VerifyInput::new(
            &m,
            &[GateStage::Fast, GateStage::Full],
            vec![],
            vec![],
            true,
        );
        let ids: Vec<&str> = verify.gates.iter().map(|g| g.gate.id.as_str()).collect();
        assert_eq!(ids, vec!["types", "lint", "rules", "tests"]);
        assert!(verify.flags.new_tests_must_fail_on_base);
        assert_eq!(verify.flags.min_coverage, None);
        let merge = VerifyInput::new(&m, &[GateStage::Merge], vec![], vec![], false);
        assert_eq!(merge.gates.len(), 1);
        assert!(!merge.flags.new_tests_must_fail_on_base);
    }

    #[test]
    fn facts_and_jobs_round_trip() {
        let (asked, facts) = drive(two_gates(), |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&["a"]),
            _ => pass(),
        });
        assert_eq!(
            serde_json::from_str::<VerifyFacts>(&serde_json::to_string(&facts).unwrap()).unwrap(),
            facts
        );
        for job in asked {
            assert_eq!(
                serde_json::from_str::<Job>(&serde_json::to_string(&job).unwrap()).unwrap(),
                job
            );
        }
        let class = classify(&facts);
        assert_eq!(
            serde_json::from_str::<VerifyClass>(&serde_json::to_string(&class).unwrap()).unwrap(),
            class
        );
    }

    #[test]
    fn l17_a_stored_failure_is_not_run_again() {
        let mut with = two_gates();
        with.gates.retain(|g| g.gate.id.as_str() == "tests");
        let config = with.gates[0].config.clone();
        let stored = |on| KnownGate {
            gate: GateId::parse("tests").unwrap(),
            config: config.clone(),
            on,
            run: GateRun {
                pass: false,
                failing_tests: vec![test("old::t")],
                reused: true,
            },
        };
        with.known = vec![stored(Side::Head), stored(Side::Base)];
        let (asked, facts) = drive(with, |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            _ => pass(),
        });
        assert!(asked.iter().filter_map(gate_job).next().is_none());
        assert!(matches!(classify(&facts), VerifyClass::BaseBroken { .. }));
    }

    #[test]
    fn l18_a_repair_never_asks_the_base() {
        let mut repair = two_gates();
        repair.flags.repair = true;
        let (asked, facts) = drive(repair, |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            Job::Gate(g) if g.gate.id.as_str() == "tests" => fail(&["old::t"]),
            _ => pass(),
        });
        assert!(
            !asked
                .iter()
                .filter_map(gate_job)
                .any(|(_, side, _)| side == Side::Base)
        );
        assert!(matches!(classify(&facts), VerifyClass::Work { .. }));
    }

    #[test]
    fn l18_a_test_the_base_does_not_have_is_not_a_flake() {
        let mut runs = 0;
        let (_, facts) = drive(two_gates(), |job| match job {
            Job::Mechanical(MechanicalJob::Diff) => diff(&[]),
            Job::Gate(g) if g.gate.id.as_str() == "tests" => {
                runs += 1;
                if runs == 1 {
                    fail(&["inline::fresh"])
                } else {
                    pass()
                }
            }
            _ => pass(),
        });
        assert!(matches!(classify(&facts), VerifyClass::Work { .. }));
    }
}
