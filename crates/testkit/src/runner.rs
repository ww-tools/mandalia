//! The fake runner: it claims work the way a real one would, plays what an agent or a gate
//! would do on the toy repositories, and reports raw facts. It decides nothing. Gates run by
//! the domain's own `VerifyPlan`, so the sorting of a failure is the kernel's, as it is with a
//! real runner (spec 04 section 4).
//!
//! What it does is scripted: a list of rules says, for a ticket and a kind of step, which
//! behaviour to play (write these files, emit this result, fail, hang, crash, hit a usage
//! limit); a step no rule names succeeds.

use crate::repo::{Files, changed_paths, command_passes, patch_id, run_gate};
use crate::universe::{Branch, Shared, lock};
use domain::command::{
    AgentEnd, AgentReport, Assignment, Command, Head, MergeReport, NewRunner, OutputFile, Report,
    Work,
};
use domain::model::attempt::EnvDetail;
use domain::model::infra::ExecMode;
use domain::output::{
    AgentClaim, AgentOutput, Criterion, DiagnoseOutput, Finding, ImplementOutput, PerformOutput,
    ReviewOutput,
};
use domain::time::{Money, Time};
use domain::types::{AttemptId, BlobHash, Role, RunnerId, TestName, TicketId};
use domain::verify_plan::{
    Job, JobResult, MechanicalJob, Next, Side, VerifyFacts, VerifyInput, VerifyPlan,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StepKind {
    Implement,
    Review,
    Diagnose,
    Perform,
    Verify,
    Merge,
    Command,
}

pub fn kind_of(a: &Assignment) -> StepKind {
    match &a.work {
        Work::Agent(agent) => match agent.role {
            Role::Implement => StepKind::Implement,
            Role::Review => StepKind::Review,
            Role::Diagnose => StepKind::Diagnose,
            Role::Perform | Role::Intake | Role::Onboard => StepKind::Perform,
        },
        Work::Command(_) => StepKind::Command,
        Work::Verify(_) => StepKind::Verify,
        Work::MergeCandidate(_) => StepKind::Merge,
    }
}

/// What the runner does with one assignment.
#[derive(Clone, Debug)]
pub enum Act {
    /// The step goes well.
    Ok,
    /// `implement` writes these files, and goes well.
    Write(Vec<(String, String)>),
    /// The agent stops with an error.
    Crash,
    /// The agent finishes and wrote no result.
    NoResult,
    /// The agent hits its usage limit; the limit resets at the given time, when known.
    UsageLimit(Option<Time>),
    /// The provider refuses the account's credential.
    // No scenario picks it yet; the runner already plays it.
    #[allow(dead_code)]
    Credential,
    /// The runner itself sees a failure (`image_error` and the like).
    Infra(EnvDetail),
    /// `review` finds these.
    Findings(Vec<Finding>),
    /// `diagnose` answers this.
    Diagnose(DiagnoseOutput),
    /// `verify` finds the first gate failing on the change (and passing on the base).
    GateFails,
    /// The merge candidate does not apply.
    Conflict,
    /// The step hangs: nothing is reported, no progress is shown, and the runner keeps saying
    /// it is running it.
    Hang,
    /// The runner loses the step: nothing is reported and it is not mentioned again.
    Lose,
    /// Report exactly this.
    Raw(Box<Report>),
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub ticket: Option<TicketId>,
    pub kind: Option<StepKind>,
    pub act: Act,
    /// How many times it applies; `None` for always.
    pub times: Option<u32>,
}

impl Rule {
    pub fn always(kind: StepKind, act: Act) -> Rule {
        Rule {
            ticket: None,
            kind: Some(kind),
            act,
            times: None,
        }
    }

    pub fn times(kind: StepKind, act: Act, times: u32) -> Rule {
        Rule {
            ticket: None,
            kind: Some(kind),
            act,
            times: Some(times),
        }
    }

    pub fn for_ticket(mut self, ticket: &TicketId) -> Rule {
        self.ticket = Some(ticket.clone());
        self
    }
}

pub struct Runner {
    pub id: RunnerId,
    pub capacity: u32,
    pub script: Vec<Rule>,
    /// Attempts the runner says it is running and never finishes.
    pub hung: Vec<AttemptId>,
    /// What each agent attempt costs.
    pub cost: Money,
    /// What was played, in order.
    pub played: Vec<(AttemptId, Option<TicketId>, StepKind)>,
    count: u64,
}

fn blob(name: &str) -> BlobHash {
    BlobHash::of(name.as_bytes())
}

impl Runner {
    pub fn new(id: &str, capacity: u32) -> Runner {
        Runner {
            id: RunnerId::parse(id).expect("a runner id"),
            capacity,
            script: Vec::new(),
            hung: Vec::new(),
            cost: Money::ZERO,
            played: Vec::new(),
            count: 0,
        }
    }

    pub fn register(&self) -> Command {
        Command::RunnerRegister(NewRunner {
            id: self.id.clone(),
            labels: vec!["linux".to_string()],
            capacity: self.capacity,
            modes: vec![ExecMode::Container],
        })
    }

    pub fn claim(&self) -> Command {
        Command::RunnerClaim {
            runner: self.id.clone(),
        }
    }

    /// The runner's heartbeat: it says what it is running, and shows no progress.
    pub fn heartbeat(&self) -> Command {
        Command::RunnerHeartbeat {
            runner: self.id.clone(),
            progress: Vec::new(),
            running: self.hung.clone(),
        }
    }

    fn pick(&mut self, ticket: Option<&TicketId>, kind: StepKind) -> Act {
        for rule in &mut self.script {
            let wants_ticket = rule.ticket.as_ref().is_none_or(|t| Some(t) == ticket);
            let wants_kind = rule.kind.is_none_or(|k| k == kind);
            if !(wants_ticket && wants_kind) || rule.times == Some(0) {
                continue;
            }
            if let Some(n) = rule.times.as_mut() {
                *n -= 1;
            }
            return rule.act.clone();
        }
        Act::Ok
    }

    /// Plays one assignment. `None` means the runner reports nothing.
    pub fn play(
        &mut self,
        world: &Shared,
        a: &Assignment,
        artifact: Option<&str>,
    ) -> Option<Report> {
        let act = self.pick(a.ticket.as_ref(), kind_of(a));
        self.play_act(world, a, act, artifact)
    }

    /// Plays one assignment the way `act` says.
    pub fn play_act(
        &mut self,
        world: &Shared,
        a: &Assignment,
        act: Act,
        artifact: Option<&str>,
    ) -> Option<Report> {
        let kind = kind_of(a);
        self.played.push((a.attempt, a.ticket.clone(), kind));
        self.count += 1;
        match act {
            Act::Hang => {
                self.hung.push(a.attempt);
                None
            }
            Act::Lose => None,
            Act::Infra(detail) => Some(Report::Infra(detail)),
            Act::Raw(report) => Some(*report),
            Act::Conflict if kind == StepKind::Merge => {
                Some(Report::MergeCandidate(MergeReport::Conflict))
            }
            Act::Crash => Some(self.agent_end(AgentEnd::Crashed, None, None)),
            Act::UsageLimit(resets) => {
                Some(self.agent_end(AgentEnd::UsageLimited { resets }, None, None))
            }
            Act::Credential => Some(self.agent_end(AgentEnd::CredentialRejected, None, None)),
            Act::NoResult => Some(self.agent_end(AgentEnd::Finished, None, None)),
            // The workspace was deleted under the step: that is the runner's own trouble.
            _ if self.workspace_missing(world, a, kind) => {
                Some(Report::Infra(EnvDetail::EngineError))
            }
            other @ (Act::Ok
            | Act::Write(_)
            | Act::Findings(_)
            | Act::Diagnose(_)
            | Act::GateFails
            | Act::Conflict) => Some(match &a.work {
                Work::Agent(_) => self.agent(world, a, other, artifact),
                Work::Command(c) => Report::Command {
                    exit_code: 0,
                    outputs: c
                        .outputs
                        .iter()
                        .map(|name| OutputFile {
                            name: name.clone(),
                            blob: blob(name),
                        })
                        .collect(),
                },
                Work::Verify(w) => {
                    let mut u = lock(world);
                    let repo = u.repo(&a.project);
                    let mut head = w
                        .workspace
                        .checkout
                        .as_ref()
                        .map(|c| repo.files(c))
                        .unwrap_or_default();
                    let base = repo.files(&w.workspace.base);
                    drop(u);
                    if matches!(other, Act::GateFails)
                        && let Some(first) = w.input.gates.first()
                    {
                        head.insert(
                            "zz-injected".to_string(),
                            format!("FAIL {} suite::injected", first.gate.id),
                        );
                    }
                    Report::Verify(follow_plan(&w.input, &head, &base))
                }
                Work::MergeCandidate(w) => self.merge(world, a, w),
            }),
        }
    }

    /// True when a step that works on a ticket's branch has no branch to work on.
    fn workspace_missing(&self, world: &Shared, a: &Assignment, kind: StepKind) -> bool {
        let needs = match (&a.work, kind) {
            (Work::Verify(_), _) | (Work::MergeCandidate(_), _) => true,
            (Work::Agent(agent), StepKind::Review) => agent.workspace.is_some(),
            (Work::Agent(_) | Work::Command(_), _) => false,
        };
        needs
            && a.ticket
                .as_ref()
                .is_some_and(|t| !lock(world).branches.contains_key(t))
    }

    fn agent_end(&self, end: AgentEnd, result: Option<AgentOutput>, head: Option<Head>) -> Report {
        Report::Agent(Box::new(AgentReport {
            end,
            result,
            invalid: Vec::new(),
            head,
            cost: self.cost,
            tokens_in: 10,
            tokens_out: 10,
            inputs_opened: Vec::new(),
            files: Vec::new(),
            usage: Vec::new(),
        }))
    }

    fn agent(
        &mut self,
        world: &Shared,
        a: &Assignment,
        act: Act,
        artifact: Option<&str>,
    ) -> Report {
        let Work::Agent(agent) = &a.work else {
            return self.agent_end(AgentEnd::Crashed, None, None);
        };
        match agent.role {
            Role::Implement => {
                let head = a
                    .ticket
                    .as_ref()
                    .zip(agent.workspace.as_ref())
                    .map(|(ticket, ws)| {
                        let writes = match &act {
                            Act::Write(list) => list.clone(),
                            Act::Ok
                            | Act::Crash
                            | Act::NoResult
                            | Act::UsageLimit(_)
                            | Act::Credential
                            | Act::Infra(_)
                            | Act::Findings(_)
                            | Act::Diagnose(_)
                            | Act::Conflict
                            | Act::GateFails
                            | Act::Hang
                            | Act::Lose
                            | Act::Raw(_) => Vec::new(),
                        };
                        self.write(world, &a.project, ticket, ws, writes)
                    });
                let result = AgentOutput::Implement(ImplementOutput {
                    claim: AgentClaim::Done,
                    summary: "done".to_string(),
                    plain_summary: "it works".to_string(),
                    evidence: Vec::new(),
                    questions: Vec::new(),
                    discovered: Vec::new(),
                });
                self.agent_end(AgentEnd::Finished, Some(result), head)
            }
            Role::Review => {
                let findings = if let Act::Findings(list) = act {
                    list
                } else {
                    Vec::new()
                };
                let result = AgentOutput::Review(ReviewOutput { findings });
                self.agent_end(AgentEnd::Finished, Some(result), None)
            }
            Role::Diagnose => {
                let out = if let Act::Diagnose(out) = act {
                    out
                } else {
                    DiagnoseOutput::Rewrite {
                        why: "the request was unclear".to_string(),
                        body: "a clearer request".to_string(),
                        criteria: vec![Criterion::Command {
                            run: "true".to_string(),
                            says: "it passes".to_string(),
                        }],
                    }
                };
                self.agent_end(AgentEnd::Finished, Some(AgentOutput::Diagnose(out)), None)
            }
            Role::Perform | Role::Intake | Role::Onboard => {
                let name = artifact.unwrap_or("result").to_string();
                let result = AgentOutput::Perform(PerformOutput {
                    claim: AgentClaim::Done,
                    summary: "done".to_string(),
                    plain_summary: "it works".to_string(),
                    artifacts: vec![name.clone()],
                    questions: Vec::new(),
                    discovered: Vec::new(),
                });
                let Report::Agent(mut report) =
                    self.agent_end(AgentEnd::Finished, Some(result), None)
                else {
                    return self.agent_end(AgentEnd::Crashed, None, None);
                };
                report.files = vec![OutputFile {
                    blob: blob(&name),
                    name,
                }];
                Report::Agent(report)
            }
        }
    }

    /// The agent writes into the ticket's branch and commits.
    fn write(
        &mut self,
        world: &Shared,
        project: &domain::types::ProjectId,
        ticket: &TicketId,
        ws: &domain::command::WorkspaceSpec,
        writes: Vec<(String, String)>,
    ) -> Head {
        let mut u = lock(world);
        let branch = u.branches.entry(ticket.clone()).or_insert_with(|| Branch {
            base: ws.base.clone(),
            head: ws.base.clone(),
            writes: Files::new(),
            pushed: false,
        });
        if ws.merge_base_first {
            branch.base = ws.base.clone();
        }
        let round = branch.writes.len();
        if writes.is_empty() {
            branch.writes.insert(
                format!("src/{ticket}-{round}.txt"),
                format!("work of {ticket}, round {round}"),
            );
        }
        for (path, content) in writes {
            branch.writes.insert(path, content);
        }
        let (base, parent, writes) = (
            branch.base.clone(),
            branch.head.clone(),
            branch.writes.clone(),
        );
        let repo = u.repo(project);
        let mut files = repo.files(&base);
        files.extend(writes.clone());
        let sha = repo.commit(&parent, files);
        let tree = repo.tree(&sha);
        if let Some(b) = u.branches.get_mut(ticket) {
            b.head = sha.clone();
        }
        Head {
            sha,
            tree,
            patch_id: patch_id(&writes),
            base,
        }
    }

    /// The change on top of `onto`, checked with the merge gates.
    fn merge(&mut self, world: &Shared, a: &Assignment, w: &domain::command::MergeWork) -> Report {
        let Some(ticket) = a.ticket.as_ref() else {
            return Report::MergeCandidate(MergeReport::Conflict);
        };
        let mut u = lock(world);
        let Some(branch) = u.branches.get(ticket).cloned() else {
            return Report::MergeCandidate(MergeReport::Conflict);
        };
        let repo = u.repo(&a.project);
        let onto = repo.files(&w.onto);
        let base = repo.files(&branch.base);
        let conflicts = branch
            .writes
            .iter()
            .any(|(p, c)| onto.get(p) != base.get(p) && onto.get(p) != Some(c));
        if conflicts {
            return Report::MergeCandidate(MergeReport::Conflict);
        }
        let mut files = onto.clone();
        files.extend(branch.writes);
        let commit = repo.commit(&w.onto, files.clone());
        let tree = repo.tree(&commit);
        drop(u);
        let facts = follow_plan(&w.input, &files, &onto);
        Report::MergeCandidate(MergeReport::Candidate {
            commit,
            tree,
            base: w.onto.clone(),
            facts: Box::new(facts),
        })
    }
}

/// What the runner does for the jobs of a verify plan: the same loop for `verify` and for the
/// merge candidate's gate stage.
fn follow_plan(input: &VerifyInput, head: &Files, base: &Files) -> VerifyFacts {
    let mut plan = VerifyPlan::new(input.clone());
    for _ in 0..500 {
        match plan.next_job() {
            Next::Done(facts) => return facts,
            Next::Run(job) => {
                let result = run_job(&job, head, base);
                plan.record(&job, result);
            }
        }
    }
    plan.facts().clone()
}

fn names(list: Vec<String>) -> Vec<TestName> {
    list.iter()
        .filter_map(|t| TestName::parse(t).ok())
        .collect()
}

fn run_job(job: &Job, head: &Files, base: &Files) -> JobResult {
    let side = |on: &Side| if *on == Side::Head { head } else { base };
    match job {
        Job::Gate(g) => {
            let outcome = run_gate(
                side(&g.on),
                g.gate.id.as_str(),
                g.on == Side::Head && !g.alone,
            );
            JobResult {
                pass: outcome.pass,
                failing_tests: names(outcome.failing),
                ..JobResult::default()
            }
        }
        Job::Criterion(c) => {
            let command = match &c.criterion {
                Criterion::Command { run, .. } => run.as_str(),
                Criterion::Test { selector, .. } => selector.as_str(),
                Criterion::Artifact { name, .. } => name.as_str(),
                Criterion::Judgement { text } => text.as_str(),
            };
            JobResult {
                pass: command_passes(side(&c.on), command),
                detail: command.to_string(),
                ..JobResult::default()
            }
        }
        Job::Mechanical(MechanicalJob::Diff) => {
            let paths = changed_paths(base, head);
            let tests = paths
                .iter()
                .filter(|p| p.starts_with("tests/"))
                .cloned()
                .collect();
            JobResult {
                pass: !paths.is_empty(),
                new_or_changed_tests: names(tests),
                ..JobResult::default()
            }
        }
        Job::Mechanical(MechanicalJob::NewTestsOnBase { tests }) => {
            // A new test fails on the base, as it should, unless its file says it tests nothing.
            let failing = tests
                .iter()
                .filter(|t| {
                    !head
                        .get(t.as_str())
                        .is_some_and(|content| content.contains("VACUOUS"))
                })
                .cloned()
                .collect();
            JobResult {
                pass: true,
                failing_tests: failing,
                ..JobResult::default()
            }
        }
        Job::Mechanical(MechanicalJob::Coverage) => JobResult {
            pass: true,
            coverage_percent: Some(100),
            ..JobResult::default()
        },
    }
}
