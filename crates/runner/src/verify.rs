//! `verify` and the merge candidate: the kernel's own plan (`VerifyPlan`) says what to run,
//! each job in its own container, and the runner writes down what it saw.

use crate::checks::{self, Container};
use crate::deliver::Outcome;
use crate::reports::{self, Case};
use crate::sandbox::Halt;
use crate::task::{self, Handed, Job};
use adapters::repos::Candidate;
use adapters::workspace::BaseMerge;
use domain::command::{MergeReport, MergeWork, Report, VerifyWork};
use domain::manifest::{Env, Gate, GateNetwork};
use domain::output::Criterion;
use domain::time::Span;
use domain::types::{CommitSha, GateId, Network, TestName};
use domain::verify_plan::{
    BaseUpdate, Job as Planned, JobResult, MechanicalJob, Next, Side, VerifyFacts, VerifyInput,
    VerifyPlan,
};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// More jobs than any plan asks for: a plan that does not end is a fault.
const MOST_JOBS: u32 = 1000;

/// What is checked out now.
#[derive(Clone, PartialEq, Eq)]
enum At {
    Head,
    Base,
    /// An older commit (the base, or the one a test criterion names) with the change's test
    /// files put on top.
    WithTests(CommitSha),
}

/// What one gate showed.
struct Ran {
    pass: bool,
    /// `None` when the gate writes no test report, or wrote none this time.
    cases: Option<Vec<Case>>,
    tail: String,
}

struct Checking<'a, 'b> {
    job: &'a Job<'b>,
    env: &'a Env,
    input: &'a VerifyInput,
    head: CommitSha,
    base: CommitSha,
    /// Where the change left the base: what the change itself is.
    fork: CommitSha,
    at: Option<At>,
    set_up: bool,
    changed: Vec<(char, String)>,
    tests: Vec<String>,
    lcov: Option<String>,
    /// A gate has run on the change itself.
    ran_head: bool,
    /// The test cases each gate reported on each checkout, for the criteria that name them.
    seen: Vec<(GateId, At, Option<Vec<Case>>, bool)>,
}

fn network(gate: &Gate) -> Network {
    match gate.network {
        GateNetwork::None => Network::None,
        GateNetwork::Open { .. } => Network::Open,
    }
}

impl Checking<'_, '_> {
    fn check_out(&mut self, want: At) -> Result<(), Halt> {
        if self.at.as_ref() == Some(&want) {
            return Ok(());
        }
        let commit = match &want {
            At::Head => &self.head,
            At::Base => &self.base,
            At::WithTests(commit) => commit,
        };
        let spec = task::at_commit(self.job.ticket()?, commit);
        checks::prepare(self.job, &spec, false)?;
        if matches!(want, At::WithTests(_)) {
            self.overlay()?;
        }
        // Gates write beside the sources, so the step's user gets the files.
        checks::prepare_owner(self.job)?;
        self.at = Some(want);
        self.set_up = false;
        Ok(())
    }

    /// Puts the change's test files onto the base.
    fn overlay(&self) -> Result<(), Halt> {
        self.job
            .shared
            .workspaces
            .take_files(
                &self.job.assignment.project,
                self.job.ticket()?,
                &self.head,
                &self.tests,
            )
            .map_err(Halt::adapter)
    }

    /// `limit` is the longest this one container may take, within the step's own.
    fn container(
        &self,
        command: &str,
        network: Network,
        limit: Option<Span>,
    ) -> Result<(i32, String), Halt> {
        let mut mounts = vec![checks::workspace_mount(self.job, false)?];
        mounts.extend(checks::caches(self.job, self.env)?);
        let own = limit.and_then(|l| u64::try_from(l.millis()).ok());
        let job = Job {
            deadline: own.map_or(self.job.deadline, |l| {
                self.job
                    .deadline
                    .min(Instant::now() + Duration::from_millis(l))
            }),
            ..*self.job
        };
        let end = checks::run(
            &job,
            Container {
                command: checks::shell(command),
                env: checks::plain_env(),
                mounts,
                folder: checks::WORKSPACE,
                network,
                env_of: self.env,
            },
        )?;
        Ok((end.exit_code, end.tail))
    }

    /// Fetches what the project needs, with network, once for each checkout. The message is
    /// why it failed.
    fn setup(&mut self) -> Result<Option<String>, Halt> {
        if self.set_up {
            return Ok(None);
        }
        for command in &self.env.setup {
            checks::say(self.job, &format!("Preparing: {command}"));
            let (code, tail) = self.container(command, Network::Open, None)?;
            if code != 0 {
                return Ok(Some(format!("preparing the project did not work: {tail}")));
            }
        }
        self.set_up = true;
        Ok(None)
    }

    fn workspace(&self) -> std::path::PathBuf {
        let ticket = self.job.assignment.ticket.as_ref();
        ticket.map_or_else(Default::default, |t| {
            self.job
                .shared
                .workspaces
                .dir(&self.job.assignment.project, t)
        })
    }

    fn gate(&mut self, gate: &Gate, at: &At) -> Result<Ran, Halt> {
        self.check_out(at.clone())?;
        if let Some(why) = self.setup()? {
            return Ok(Ran {
                pass: false,
                cases: None,
                tail: why,
            });
        }
        let dir = self.workspace();
        let report = gate.junit.as_deref();
        // A report left from before, or committed with the change, must not be read as this
        // run's.
        let lcov = self.input.flags.lcov.as_str();
        let coverage = (*at == At::Head).then_some(lcov);
        for name in report.into_iter().chain(coverage) {
            if let Some(old) = checks::inside(&dir, name) {
                let _ = std::fs::remove_file(old);
            }
        }
        checks::say(self.job, &format!("Running the check {}", gate.id));
        let (code, tail) = self.container(&gate.run, network(gate), Some(gate.timeout))?;
        let cases = report
            .and_then(|r| checks::read_plain(&dir, r))
            .map(|bytes| reports::junit(&String::from_utf8_lossy(&bytes)));
        if *at == At::Head {
            self.ran_head = true;
            if let Some(found) = checks::read_plain(&dir, lcov) {
                self.lcov = Some(String::from_utf8_lossy(&found).into_owned());
            }
        }
        let pass = code == 0;
        self.seen.retain(|(g, a, ..)| (g, a) != (&gate.id, at));
        self.seen
            .push((gate.id.clone(), at.clone(), cases.clone(), pass));
        Ok(Ran { pass, cases, tail })
    }

    /// The names of the failed tests. A test in a file the change added or changed goes by
    /// the file's path, which is how the plan knows the change's own tests.
    fn failing(&self, cases: &[Case]) -> Vec<TestName> {
        let names: BTreeSet<String> = cases
            .iter()
            .filter(|c| c.failed)
            .map(|c| {
                self.tests
                    .iter()
                    .find(|path| c.is_in(path))
                    .cloned()
                    .unwrap_or_else(|| c.full())
            })
            .collect();
        names
            .iter()
            .filter_map(|n| TestName::parse(n).ok())
            .collect()
    }

    fn diff(&mut self) -> Result<JobResult, Halt> {
        let repos = self.job.shared.workspaces.repos();
        self.changed = repos
            .changed(&self.job.assignment.project, &self.fork, &self.head)
            .map_err(Halt::adapter)?;
        self.tests = self
            .changed
            .iter()
            .filter(|(status, path)| *status != 'D' && reports::is_test_file(path))
            .map(|(_, path)| path.clone())
            .collect();
        Ok(JobResult {
            pass: !self.changed.is_empty(),
            new_or_changed_tests: self
                .tests
                .iter()
                .filter_map(|p| TestName::parse(p).ok())
                .collect(),
            ..JobResult::default()
        })
    }

    /// Every gate on one checkout; the test cases of all of them, and whether a gate that
    /// wrote no report failed. A gate that already ran there is not run again (L17).
    fn every_gate(&mut self, at: &At) -> Result<(Vec<Case>, bool), Halt> {
        let gates: Vec<Gate> = self.input.gates.iter().map(|d| d.gate.clone()).collect();
        let (mut cases, mut blind_failure) = (Vec::new(), false);
        for gate in gates {
            let found = self
                .seen
                .iter()
                .find(|(g, a, ..)| (g, a) == (&gate.id, at))
                .map(|(_, _, cases, pass)| (cases.clone(), *pass));
            let (found, pass) = match found {
                Some(known) => known,
                None => {
                    let ran = self.gate(&gate, at)?;
                    (ran.cases, ran.pass)
                }
            };
            match found {
                Some(found) => cases.extend(found),
                None => blind_failure |= !pass,
            }
        }
        Ok((cases, blind_failure))
    }

    /// Which of the change's tests fail on the base, as new tests must.
    fn new_tests(&mut self, tests: &[TestName]) -> Result<JobResult, Halt> {
        // A check made for a finding must fail on the code that had it, not on the base.
        let named = self.input.criteria.iter().find_map(Criterion::fails_on);
        let on = named.unwrap_or(&self.base).clone();
        let (cases, blind_failure) = self.every_gate(&At::WithTests(on))?;
        let failing = tests
            .iter()
            .filter(|test| {
                let mut own = cases.iter().filter(|c| c.is_in(test.as_str())).peekable();
                if own.peek().is_some() {
                    own.any(|c| c.failed)
                } else {
                    blind_failure
                }
            })
            .cloned()
            .collect();
        Ok(JobResult {
            pass: true,
            failing_tests: failing,
            ..JobResult::default()
        })
    }

    /// A test criterion is seen through the gates' test reports.
    fn selected(
        &mut self,
        selector: &str,
        fails_on: Option<&CommitSha>,
        on: Side,
    ) -> Result<JobResult, Halt> {
        let at = match on {
            Side::Head => At::Head,
            Side::Base => At::WithTests(fails_on.unwrap_or(&self.base).clone()),
        };
        let (cases, _) = self.every_gate(&at)?;
        let found: Vec<&Case> = cases.iter().filter(|c| c.matches(selector)).collect();
        let pass = !found.is_empty() && found.iter().all(|c| !c.failed && !c.skipped);
        let detail = if found.is_empty() {
            format!("no check reported a test called {selector}")
        } else if pass {
            format!("the test {selector} passes")
        } else {
            format!("the test {selector} does not pass")
        };
        Ok(JobResult {
            pass,
            detail,
            ..JobResult::default()
        })
    }

    /// Which of these tests the gate reports on the base at all. A run there that failed and
    /// reports none says nothing: the change is not blamed for it.
    fn tests_on_base(&mut self, gate: &Gate, tests: &[TestName]) -> Result<JobResult, Halt> {
        let ran = self.gate(gate, &At::Base)?;
        let Some(cases) = ran.cases.filter(|c| ran.pass || !c.is_empty()) else {
            return Err(Halt::engine(format!(
                "the check reported no test on the older version: {}",
                ran.tail
            )));
        };
        Ok(JobResult {
            pass: true,
            found_tests: tests
                .iter()
                .filter(|t| cases.iter().any(|c| c.full() == t.as_str()))
                .cloned()
                .collect(),
            ..JobResult::default()
        })
    }

    fn criterion(&mut self, criterion: &Criterion, on: Side) -> Result<JobResult, Halt> {
        match criterion {
            Criterion::Command { run, .. } => {
                self.check_out(match on {
                    Side::Head => At::Head,
                    Side::Base => At::Base,
                })?;
                if let Some(why) = self.setup()? {
                    return Ok(JobResult {
                        detail: why,
                        ..JobResult::default()
                    });
                }
                checks::say(self.job, &format!("Running: {run}"));
                let (code, tail) = self.container(run, Network::None, None)?;
                Ok(JobResult {
                    pass: code == 0,
                    detail: tail,
                    ..JobResult::default()
                })
            }
            Criterion::Test {
                selector, fails_on, ..
            } => self.selected(selector, fails_on.as_ref(), on),
            Criterion::Artifact { .. } | Criterion::Judgement { .. } => Ok(JobResult {
                pass: true,
                ..JobResult::default()
            }),
        }
    }

    fn coverage(&mut self) -> Result<JobResult, Halt> {
        // Gates whose results were already known were not run, so there is no report yet.
        if self.lcov.is_none() && !self.ran_head {
            self.every_gate(&At::Head)?;
        }
        let repos = self.job.shared.workspaces.repos();
        let patch = repos
            .patch(&self.job.assignment.project, &self.fork, &self.head)
            .map_err(Halt::adapter)?;
        let added = reports::added_lines(&String::from_utf8_lossy(&patch));
        let percent = match &self.lcov {
            Some(lcov) => reports::coverage(lcov, &added).unwrap_or(100),
            None => {
                let lcov = &self.input.flags.lcov;
                checks::say(self.job, &format!("No check wrote {lcov}."));
                0
            }
        };
        Ok(JobResult {
            pass: true,
            coverage_percent: Some(percent),
            ..JobResult::default()
        })
    }

    fn one(&mut self, planned: &Planned) -> Result<JobResult, Halt> {
        match planned {
            Planned::Mechanical(MechanicalJob::Diff) => self.diff(),
            Planned::Mechanical(MechanicalJob::NewTestsOnBase { tests }) => self.new_tests(tests),
            Planned::Mechanical(MechanicalJob::Coverage) => self.coverage(),
            Planned::Mechanical(MechanicalJob::TestsOnBase { gate, tests }) => {
                self.tests_on_base(gate, tests)
            }
            Planned::Gate(g) => {
                let at = match g.on {
                    Side::Head => At::Head,
                    Side::Base => At::Base,
                };
                let ran = self.gate(&g.gate, &at)?;
                let failing = self.failing(ran.cases.as_deref().unwrap_or_default());
                Ok(JobResult {
                    pass: ran.pass,
                    failing_tests: failing,
                    detail: ran.tail,
                    ..JobResult::default()
                })
            }
            Planned::Criterion(c) => self.criterion(&c.criterion, c.on),
        }
    }

    fn follow(mut self) -> Result<VerifyFacts, Halt> {
        let mut plan = VerifyPlan::new(self.input.clone());
        for _ in 0..MOST_JOBS {
            match plan.next_job() {
                Next::Done(facts) => return Ok(facts),
                Next::Run(planned) => {
                    let result = self.one(&planned)?;
                    plan.record(&planned, result);
                }
            }
        }
        Err(Halt::engine("the checks did not come to an end"))
    }
}

fn checking<'a, 'b>(
    job: &'a Job<'b>,
    env: &'a Env,
    input: &'a VerifyInput,
    head: CommitSha,
    base: CommitSha,
    fork: CommitSha,
) -> Checking<'a, 'b> {
    Checking {
        job,
        env,
        input,
        head,
        base,
        fork,
        at: None,
        set_up: false,
        changed: Vec::new(),
        tests: Vec::new(),
        lcov: None,
        ran_head: false,
        seen: Vec::new(),
    }
}

pub(crate) fn run(job: &Job<'_>, work: &VerifyWork) -> Result<Outcome, Halt> {
    let ticket = job.ticket()?;
    let update = if work.workspace.merge_base_first {
        Some(bring_up_to_date(job, work)?)
    } else {
        None
    };
    if update == Some(BaseUpdate::Conflict) {
        return Ok(Outcome::of(Report::Verify(VerifyFacts {
            update,
            ..VerifyFacts::default()
        })));
    }
    let known = job
        .shared
        .workspaces
        .head(&job.assignment.project, ticket)
        .map_err(Halt::adapter)?
        .ok_or_else(|| Halt::engine("there is no change to check"))?;
    let head = work.workspace.checkout.clone().unwrap_or(known.sha);
    let base = work.workspace.base.clone();
    let mut facts = checking(job, &work.env, &work.input, head, base, known.base).follow()?;
    facts.update = update;
    Ok(Outcome::of(Report::Verify(facts)))
}

/// Main goes into the ticket's branch, by the runner itself and with no agent, and the
/// branch is handed over.
fn bring_up_to_date(job: &Job<'_>, work: &VerifyWork) -> Result<BaseUpdate, Halt> {
    checks::say(job, "Adding the newest version to the change.");
    let prepared = checks::prepare(job, &work.workspace, false)?;
    if prepared.merge == BaseMerge::Conflicted {
        return Ok(BaseUpdate::Conflict);
    }
    match task::hand_over(job)? {
        Handed::Over(Some(head)) => Ok(BaseUpdate::Merged(head)),
        Handed::Over(None) => Err(Halt::engine("there is no change to check")),
        Handed::Leaked(said) => Err(Halt::engine(said.join(" "))),
    }
}

/// The change on top of current main, built in the project's repository and checked in the
/// request's workspace.
pub(crate) fn merge(job: &Job<'_>, work: &MergeWork) -> Result<Outcome, Halt> {
    let ticket = job.ticket()?;
    let built = job
        .shared
        .workspaces
        .repos()
        .candidate(&job.assignment.project, ticket, &work.onto)
        .map_err(Halt::adapter)?;
    let (commit, tree) = match built {
        Candidate::Conflict => {
            checks::say(job, "The change does not fit on top of the newest version.");
            return Ok(Outcome::of(Report::MergeCandidate(MergeReport::Conflict)));
        }
        Candidate::Built { commit, tree } => (commit, tree),
    };
    let onto = work.onto.clone();
    let mut input = work.input.clone();
    let of_tree = work.known_trees.iter().filter(|(t, _)| t == &tree);
    input.known.extend(of_tree.map(|(_, known)| known.clone()));
    let facts = checking(
        job,
        &work.env,
        &input,
        commit.clone(),
        onto.clone(),
        onto.clone(),
    )
    .follow()?;
    Ok(Outcome::of(Report::MergeCandidate(
        MergeReport::Candidate {
            commit,
            tree,
            base: onto,
            facts: Box::new(facts),
        },
    )))
}
