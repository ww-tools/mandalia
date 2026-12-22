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
    AgentEnd, AgentReport, Assignment, Command, Head, MergeReport, NewRunner, OutputFile,
    ProbeAnswer, ProbeRow, ProbeWork, Report, Work, WorkspaceSpec,
};
use domain::model::attempt::{EnvDetail, Markers};
use domain::model::infra::ExecMode;
use domain::output::{
    AgentClaim, AgentOutput, CheckKind, Criterion, DiagnoseOutput, Discovered, DraftRequest,
    Finding, ImplementOutput, IntakeOutput, OnboardOutput, PerformOutput, ProposedCheck, Question,
    ReviewOutput,
};
use domain::time::{Money, Time};
use domain::types::{AttemptId, BlobHash, GateStage, Profile, Role, RunnerId, TestName, TicketId};
use domain::verify_plan::{
    BaseUpdate, Job, JobResult, MechanicalJob, Next, Side, VerifyFacts, VerifyInput, VerifyPlan,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StepKind {
    Implement,
    Review,
    Diagnose,
    Perform,
    Intake,
    Onboard,
    Verify,
    Merge,
    Command,
    Probe,
}

fn command(run: &str) -> Criterion {
    Criterion::Command {
        run: run.to_string(),
        says: "it passes".to_string(),
    }
}

/// Every command of a probe passes, or with `fails` every check fails.
fn probe(work: &ProbeWork, fails: bool) -> Report {
    let setup = work.env.setup.iter().map(|run| (run, true));
    let checks = work.checks.iter().map(|run| (run, false));
    let rows = setup.chain(checks).map(|(run, setup)| ProbeRow {
        run: run.clone(),
        setup,
        answer: if fails && !setup {
            ProbeAnswer::Failed {
                last_lines: "it failed".to_string(),
            }
        } else {
            ProbeAnswer::Passed
        },
    });
    Report::Probe(rows.collect())
}

pub fn kind_of(a: &Assignment) -> StepKind {
    match &a.work {
        Work::Agent(agent) => match agent.role {
            Role::Implement => StepKind::Implement,
            Role::Review => StepKind::Review,
            Role::Diagnose => StepKind::Diagnose,
            Role::Perform => StepKind::Perform,
            Role::Intake => StepKind::Intake,
            Role::Onboard => StepKind::Onboard,
        },
        Work::Command(_) => StepKind::Command,
        Work::Verify(_) => StepKind::Verify,
        Work::MergeCandidate(_) => StepKind::Merge,
        Work::Probe(_) => StepKind::Probe,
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
    Credential,
    /// The runner itself sees a failure (`image_error` and the like).
    Infra(EnvDetail),
    /// `review` finds these.
    Findings(Vec<Finding>),
    /// `diagnose` answers this.
    Diagnose(DiagnoseOutput),
    /// The agent wrote a result of the wrong shape.
    Broken,
    /// The result the agent wrote stops half way.
    Truncated,
    /// `implement` or `perform` cannot go on and asks these.
    Ask(Vec<Question>),
    /// `implement` or `perform` goes well and says what other work it found.
    Discover(Vec<Discovered>),
    /// `verify` finds the first gate failing on the change (and passing on the base).
    GateFails,
    /// The merge candidate does not apply.
    Conflict,
    /// The step hangs: nothing is reported, no progress is shown, and the runner keeps saying
    /// it is running it.
    Hang,
    /// The runner loses the step: nothing is reported and it is not mentioned again.
    Lose,
    /// The step never ends and keeps printing: each heartbeat shows more output.
    HangPrinting,
    /// The step never ends; its heartbeats say it has cost this much so far.
    Spend(Money),
    /// The step goes well, but its report is kept back and nothing more is said of the
    /// attempt, until `World::deliver_late` hands it in after the attempt has ended.
    Late,
    /// The computer ends the step after an agent has spent this much; a step with no agent
    /// is the computer's failure and nothing more.
    CutOff(Money),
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
    /// What the heartbeats show of the hung attempts that print or spend.
    busy: BTreeMap<AttemptId, Markers>,
    /// Reports kept back by `Act::Late`.
    pub late: Vec<(Assignment, Report)>,
    /// The runner can look up an account's credential.
    pub holds_credentials: bool,
    /// What each agent attempt costs.
    pub cost: Money,
    /// What was played, in order.
    pub played: Vec<(AttemptId, Option<TicketId>, StepKind)>,
    /// The process dies holding the assignment of this place in `played`: its work is done
    /// and never reported.
    pub dies_at: Option<usize>,
    /// It died; the world starts it again.
    pub died: bool,
    /// The checks each verify step of a ticket was told to run.
    pub verified: Vec<(TicketId, Vec<String>)>,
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
            busy: BTreeMap::new(),
            late: Vec::new(),
            holds_credentials: false,
            cost: Money::ZERO,
            played: Vec::new(),
            dies_at: None,
            died: false,
            verified: Vec::new(),
            count: 0,
        }
    }

    pub fn register(&self) -> Command {
        Command::RunnerRegister(NewRunner {
            id: self.id.clone(),
            labels: vec!["linux".to_string()],
            capacity: self.capacity,
            modes: vec![ExecMode::Container],
            holds_credentials: self.holds_credentials,
        })
    }

    pub fn claim(&self) -> Command {
        Command::RunnerClaim {
            runner: self.id.clone(),
        }
    }

    /// The runner's heartbeat: it says what it is running, and what the printing and
    /// spending ones show. A step that only hangs shows nothing.
    pub fn heartbeat(&mut self) -> Command {
        for markers in self.busy.values_mut() {
            // A spending one stays silent: spend alone is not progress.
            if markers.log_bytes > 0 {
                markers.log_bytes += 100;
            }
        }
        Command::RunnerHeartbeat {
            runner: self.id.clone(),
            progress: self
                .busy
                .iter()
                .filter(|(a, _)| self.hung.contains(a))
                .map(|(a, m)| (*a, *m))
                .collect(),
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
        let report = self.play_act(world, a, act, artifact);
        if self.dies_at == Some(self.played.len() - 1) {
            self.dies_at = None;
            self.died = true;
            return None;
        }
        report
    }

    /// The process comes back: it knows nothing of what it was running.
    pub fn start_again(&mut self) -> Command {
        self.died = false;
        self.hung.clear();
        self.busy.clear();
        self.register()
    }

    /// An agent that finishes with this result.
    pub fn answer(&self, result: AgentOutput) -> Act {
        Act::Raw(Box::new(self.agent_end(
            AgentEnd::Finished,
            Some(result),
            None,
        )))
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
            Act::HangPrinting => {
                self.hung.push(a.attempt);
                let markers = Markers {
                    log_bytes: 100,
                    ..Markers::default()
                };
                self.busy.insert(a.attempt, markers);
                None
            }
            Act::Spend(cost) => {
                self.hung.push(a.attempt);
                let markers = Markers {
                    tokens_in: 10,
                    tokens_out: 10,
                    cost,
                    cost_known: true,
                    ..Markers::default()
                };
                self.busy.insert(a.attempt, markers);
                None
            }
            Act::Late => {
                let report = self.play_act(world, a, Act::Ok, artifact)?;
                self.late.push((a.clone(), report));
                None
            }
            Act::Lose => None,
            Act::Infra(detail) => Some(Report::Infra(detail)),
            Act::CutOff(cost) if matches!(a.work, Work::Agent(_)) => {
                let end = AgentEnd::CutOff(EnvDetail::EngineError);
                let mut report = self.agent_end(end, None, None);
                if let Report::Agent(agent) = &mut report {
                    agent.cost = cost;
                }
                Some(report)
            }
            Act::CutOff(_) => Some(Report::Infra(EnvDetail::EngineError)),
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
            | Act::Broken
            | Act::Truncated
            | Act::Ask(_)
            | Act::Discover(_)
            | Act::GateFails
            | Act::Conflict) => Some(match &a.work {
                Work::Agent(agent) => {
                    let role = agent.role;
                    let spoil =
                        matches!(other, Act::Broken | Act::Truncated).then(|| other.clone());
                    let report = self.agent(world, a, other, artifact);
                    match spoil {
                        Some(how) => spoiled(report, role, &how),
                        None => report,
                    }
                }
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
                    if let Some(ticket) = &a.ticket {
                        let gates = w.input.gates.iter().map(|g| g.gate.id.to_string());
                        self.verified.push((ticket.clone(), gates.collect()));
                    }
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
                    let update = w
                        .workspace
                        .merge_base_first
                        .then(|| take_in_main(world, a, &w.workspace));
                    match update {
                        Some((BaseUpdate::Conflict, _)) => Report::Verify(VerifyFacts {
                            update: Some(BaseUpdate::Conflict),
                            ..VerifyFacts::default()
                        }),
                        Some((merged, files)) => {
                            let mut facts = follow_plan(&w.input, &files, &base);
                            facts.update = Some(merged);
                            Report::Verify(facts)
                        }
                        None => Report::Verify(follow_plan(&w.input, &head, &base)),
                    }
                }
                Work::MergeCandidate(w) => self.merge(world, a, w),
                Work::Probe(p) => probe(p, matches!(other, Act::GateFails)),
            }),
        }
    }

    /// True when a step that works on a ticket's branch has no branch to work on.
    fn workspace_missing(&self, world: &Shared, a: &Assignment, kind: StepKind) -> bool {
        let needs = match (&a.work, kind) {
            (Work::Verify(_), _) | (Work::MergeCandidate(_), _) => true,
            (Work::Agent(agent), StepKind::Review) => agent.workspace.is_some(),
            (Work::Agent(_) | Work::Command(_) | Work::Probe(_), _) => false,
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
            inputs_offered: Vec::new(),
            notes_cut: false,
            files: Vec::new(),
            usage: Vec::new(),
            cost_known: true,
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
                let (claim, questions, discovered) = said(&act);
                // An agent that stops to ask has committed nothing.
                let head = (claim == AgentClaim::Done)
                    .then_some(())
                    .and(a.ticket.as_ref().zip(agent.workspace.as_ref()))
                    .map(|(ticket, ws)| {
                        let writes = if let Act::Write(list) = &act {
                            list.clone()
                        } else if matches!(act, Act::Ok) {
                            asked_file(&agent.brief.body)
                        } else {
                            Vec::new()
                        };
                        self.write(world, &a.project, ticket, ws, writes)
                    });
                let result = AgentOutput::Implement(ImplementOutput {
                    claim,
                    summary: "done".to_string(),
                    plain_summary: "it works".to_string(),
                    evidence: Vec::new(),
                    questions,
                    discovered,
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
                        effort: None,
                    }
                };
                self.agent_end(AgentEnd::Finished, Some(AgentOutput::Diagnose(out)), None)
            }
            Role::Intake => {
                let requests = vec![DraftRequest {
                    title: "Say hello".to_string(),
                    plain_summary: "The app says hello.".to_string(),
                    body: "Add a greeting.".to_string(),
                    criteria: vec![command("true")],
                    profile: Profile::Small,
                    after: Vec::new(),
                }];
                let result = AgentOutput::Intake(IntakeOutput::Draft { requests });
                self.agent_end(AgentEnd::Finished, Some(result), None)
            }
            Role::Onboard => {
                let result = AgentOutput::Onboard(OnboardOutput {
                    image: "toy:1".to_string(),
                    setup: Vec::new(),
                    checks: vec![ProposedCheck {
                        id: "tests".to_string(),
                        stage: GateStage::Full,
                        run: "run-tests".to_string(),
                        what: "The tests pass".to_string(),
                        kind: CheckKind::Tests,
                    }],
                    notes: String::new(),
                });
                self.agent_end(AgentEnd::Finished, Some(result), None)
            }
            Role::Perform => {
                let name = artifact.unwrap_or("result").to_string();
                let (claim, questions, discovered) = said(&act);
                let result = AgentOutput::Perform(PerformOutput {
                    claim,
                    summary: "done".to_string(),
                    plain_summary: "it works".to_string(),
                    artifacts: vec![name.clone()],
                    questions,
                    discovered,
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
        let mut input = w.input.clone();
        let of_tree = w.known_trees.iter().filter(|(t, _)| t == &tree);
        input.known.extend(of_tree.map(|(_, known)| known.clone()));
        let facts = follow_plan(&input, &files, &onto);
        Report::MergeCandidate(MergeReport::Candidate {
            commit,
            tree,
            base: w.onto.clone(),
            facts: Box::new(facts),
        })
    }
}

/// The file a request asks to have written word for word, as the change that saves a
/// project's setup file does.
fn asked_file(body: &str) -> Vec<(String, String)> {
    let found = body
        .strip_prefix("Make `")
        .and_then(|rest| rest.split_once("` hold exactly the text below.\n\n```toml\n"))
        .and_then(|(file, rest)| Some((file, rest.strip_suffix("```\n")?)));
    found
        .map(|(file, text)| (file.to_string(), text.to_string()))
        .into_iter()
        .collect()
}

/// What a worker's result says of itself under this act.
fn said(act: &Act) -> (AgentClaim, Vec<Question>, Vec<Discovered>) {
    if let Act::Ask(questions) = act {
        (AgentClaim::Blocked, questions.clone(), Vec::new())
    } else if let Act::Discover(found) = act {
        (AgentClaim::Done, Vec::new(), found.clone())
    } else {
        (AgentClaim::Done, Vec::new(), Vec::new())
    }
}

/// The result file as the agent left it, spoiled, and read by the parser the runner uses.
fn spoiled(report: Report, role: Role, how: &Act) -> Report {
    let Report::Agent(mut report) = report else {
        return report;
    };
    let kind = match role {
        Role::Implement => agents::ResultKind::Implement,
        Role::Review => agents::ResultKind::Review,
        Role::Diagnose => agents::ResultKind::Diagnose,
        Role::Perform => agents::ResultKind::Perform,
        Role::Intake => agents::ResultKind::Intake,
        Role::Onboard => agents::ResultKind::Onboard,
    };
    let good = report.result.take().expect("a result to spoil");
    let good = serde_json::to_value(good).expect("a result")["result"].to_string();
    agents::results::parse(kind, &good).expect("the whole result is read");
    let text = if matches!(how, Act::Truncated) {
        good[..good.len() / 2].to_string()
    } else {
        good.replacen('{', r#"{"mood":"sorry","#, 1)
    };
    report.invalid = agents::results::parse(kind, &text).expect_err("a spoiled result is refused");
    Report::Agent(report)
}

/// Main goes into the ticket's branch, as the runner does it for a branch that is behind.
fn take_in_main(world: &Shared, a: &Assignment, ws: &WorkspaceSpec) -> (BaseUpdate, Files) {
    let mut u = lock(world);
    let branch = a.ticket.as_ref().and_then(|t| u.branches.get(t).cloned());
    let (Some(ticket), Some(branch)) = (a.ticket.as_ref(), branch) else {
        return (BaseUpdate::Conflict, Files::new());
    };
    let repo = u.repo(&a.project);
    let onto = repo.files(&ws.base);
    let base = repo.files(&branch.base);
    let conflicts = branch
        .writes
        .iter()
        .any(|(p, c)| onto.get(p) != base.get(p) && onto.get(p) != Some(c));
    if conflicts {
        return (BaseUpdate::Conflict, Files::new());
    }
    let mut files = onto;
    files.extend(branch.writes.clone());
    let sha = repo.commit(&branch.head, files.clone());
    let tree = repo.tree(&sha);
    if let Some(b) = u.branches.get_mut(ticket) {
        b.base = ws.base.clone();
        b.head = sha.clone();
    }
    let head = Head {
        sha,
        tree,
        patch_id: patch_id(&branch.writes),
        base: ws.base.clone(),
    };
    (BaseUpdate::Merged(head), files)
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
        Job::Mechanical(MechanicalJob::TestsOnBase { gate, tests }) => {
            let known = run_gate(base, gate.id.as_str(), true).failing;
            JobResult {
                pass: true,
                found_tests: tests
                    .iter()
                    .filter(|t| known.iter().any(|k| k == t.as_str()))
                    .cloned()
                    .collect(),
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
