//! A small world for tests: a state, a clock, and helpers that play the parts around the
//! engine (a person, runners, a meter). Every command goes through `World::send`, which
//! checks all invariants after it, so a scenario cannot pass with a broken state.

use crate::apply::apply;
use crate::command::{
    AccountReading, AgentEnd, AgentReport, Assignment, Command, Head, MergeReport, NewCredential,
    NewKind, NewProject, NewRunner, NewTicket, OutputFile, ProbeAnswer, ProbeOutcome, ProbeRow,
    ProbeSubject, RefusalCode, Reply, Report, Work,
};
use crate::invariants;
use crate::model::account::{Reading, UsageWindow};
use crate::model::attempt::Markers;
use crate::model::infra::ExecMode;
use crate::model::ticket::TicketKind;
use crate::output::{
    AgentClaim, AgentOutput, Criterion, DiagnoseOutput, ImplementOutput, IntakeOutput,
    OnboardOutput, PerformOutput, Question, ReviewOutput,
};
use crate::policy::Policy;
use crate::state::State;
use crate::time::{Money, Span, Time};
use crate::types::{
    AccountId, AttemptId, BlobHash, CommitSha, ForgeId, PatchId, ProjectId, ProjectKey, Role,
    RunnerId, TicketId, TreeHash,
};
use crate::verify_plan::{BaseUpdate, DiffFacts, VerifyFacts};

pub(crate) struct World {
    pub state: State,
    pub now: Time,
    counter: u64,
    /// What the forge answers to the next merge effects, in order; a merge succeeds when empty.
    pub merge_script: Vec<EffectResult>,
}

pub(crate) fn hex(n: u64) -> String {
    format!("{n:040x}")
}

pub(crate) fn pass_facts() -> VerifyFacts {
    VerifyFacts {
        diff: Some(DiffFacts {
            empty: false,
            changed_tests: Vec::new(),
        }),
        ..VerifyFacts::default()
    }
}

pub(crate) fn command_criterion() -> Vec<Criterion> {
    vec![Criterion::Command {
        run: "true".to_string(),
        says: "it passes".to_string(),
    }]
}

fn yes_or_no() -> Question {
    Question {
        text: "Should it also send mail?".to_string(),
        options: vec!["Yes".to_string(), "No".to_string()],
        recommended: 1,
        reversible: true,
        effects: Vec::new(),
    }
}

impl World {
    pub fn new() -> World {
        World {
            state: State::new(Policy::default()),
            now: Time::from_millis(1_800_000_000_000),
            counter: 1,
            merge_script: Vec::new(),
        }
    }

    pub fn with_policy(policy: Policy) -> World {
        World {
            state: State::new(policy),
            ..World::new()
        }
    }

    /// Applies a command at the current time and checks every invariant afterwards.
    pub fn send(&mut self, command: Command) -> Reply {
        let mut before = self.state.clone();
        let reply = apply(&mut self.state, command, self.now);
        if matches!(reply, Reply::Refused(_)) {
            // A refusal changes nothing: not the state, and nothing for the store to write.
            assert_eq!(
                self.state, before,
                "a refused command changed the state: {reply:?}"
            );
            let mut after = self.state.clone();
            assert_eq!(
                after.take_changes(),
                before.take_changes(),
                "a refusal left changes behind: {reply:?}"
            );
        }
        let broken = invariants::check(&self.state);
        assert!(broken.is_empty(), "invariants broke: {broken:?}");
        reply
    }

    pub fn pass(&mut self, span: Span) {
        self.now = self.now.plus(span);
    }

    /// One tick, five seconds after the last thing that happened.
    pub fn tick(&mut self) {
        self.pass(Span::from_secs(5));
        self.send(Command::Tick);
    }

    pub fn ticks(&mut self, n: u32) {
        for _ in 0..n {
            self.tick();
        }
    }

    pub fn project(&mut self, id: &str, key: &str, kernel: bool) -> ProjectId {
        let project = ProjectId::parse(id).unwrap();
        let reply = self.send(Command::AddProject(Box::new(NewProject {
            id: project.clone(),
            key: ProjectKey::parse(key).unwrap(),
            name: id.to_string(),
            forge: ForgeId::parse("local").unwrap(),
            remote: None,
            default_branch: None,
            kernel_project: kernel,
            folder: None,
            manifest: None,
        })));
        assert_eq!(reply, Reply::Done);
        project
    }

    pub fn runner(&mut self, id: &str, capacity: u32) -> RunnerId {
        let runner = RunnerId::parse(id).unwrap();
        let reply = self.send(Command::RunnerRegister(NewRunner {
            id: runner.clone(),
            labels: vec!["linux".to_string()],
            capacity,
            modes: vec![ExecMode::Container],
            holds_credentials: false,
        }));
        assert_eq!(reply, Reply::Done);
        runner
    }

    pub fn ticket(&mut self, project: &ProjectId, title: &str) -> TicketId {
        let new = NewTicket::change(project.clone(), title, command_criterion());
        self.create(new)
    }

    pub fn create(&mut self, new: NewTicket) -> TicketId {
        let reply = self.send(Command::CreateTicket(Box::new(new)));
        let Reply::Created(id) = reply else {
            panic!("expected a created ticket, got {reply:?}");
        };
        id
    }

    pub fn task(&mut self, project: &ProjectId, title: &str, artifact: &str) -> TicketId {
        let mut new = NewTicket::change(project.clone(), title, Vec::new());
        new.kind = NewKind::Task {
            review: false,
            artifact: artifact.to_string(),
        };
        self.create(new)
    }

    /// The runner claims, and keeps its connection fresh by doing so.
    pub fn claim(&mut self, runner: &RunnerId) -> Vec<Assignment> {
        let reply = self.send(Command::RunnerClaim {
            runner: runner.clone(),
        });
        let Reply::Assignments(list) = reply else {
            panic!("expected assignments, got {reply:?}");
        };
        list
    }

    pub fn report(&mut self, runner: &RunnerId, attempt: AttemptId, report: Report) -> Reply {
        self.send(Command::RunnerReport {
            runner: runner.clone(),
            attempt,
            report: Box::new(report),
        })
    }

    pub fn heartbeat(
        &mut self,
        runner: &RunnerId,
        running: &[AttemptId],
        progress: &[(AttemptId, Markers)],
    ) -> Reply {
        self.send(Command::RunnerHeartbeat {
            runner: runner.clone(),
            progress: progress.to_vec(),
            running: running.to_vec(),
        })
    }

    /// A probe answers for the epoch the subject is in now.
    pub fn probe(&mut self, subject: ProbeSubject, outcome: ProbeOutcome) -> Reply {
        let epoch = self.state.probe_epoch(&subject);
        self.send(Command::CredentialProbe {
            subject,
            epoch,
            outcome,
        })
    }

    /// Records a credential named after its subject, with a canary fingerprint.
    pub fn credential(&mut self, subject: ProbeSubject, fingerprint: &str) -> Reply {
        let name = match &subject {
            ProbeSubject::Account(id) => format!("runtime.{id}.api_key"),
            ProbeSubject::Forge(id) => format!("forge.{id}"),
        };
        self.send(Command::CredentialSet(Box::new(NewCredential {
            name,
            kind: "api_key".to_string(),
            subject,
            fingerprint: fingerprint.to_string(),
            expires_at: None,
            revoke_hint: "the keys page".to_string(),
        })))
    }

    pub fn usage(&mut self, account: &str, percent: u32, resets: Time) {
        self.send(Command::UsageReading(AccountReading {
            account: AccountId::parse(account).unwrap(),
            reading: Reading::Windows(vec![UsageWindow {
                name: "5h".to_string(),
                percent,
                resets,
            }]),
        }));
    }

    pub fn next_counter(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    /// A report of success for the work an assignment asked for.
    pub fn ok_report(&mut self, work: &Work, cost: Money) -> Report {
        let n = self.next_counter();
        match work {
            Work::Agent(agent) => {
                let artifact = agent
                    .brief
                    .request_id
                    .as_ref()
                    .and_then(|t| self.state.ticket(t))
                    .and_then(|t| match &t.kind {
                        TicketKind::Task { artifact, .. } => Some(artifact.clone()),
                        TicketKind::Change | TicketKind::Question(_) | TicketKind::Todo => None,
                    })
                    .unwrap_or_else(|| "result".to_string());
                let result = match agent.role {
                    Role::Implement => AgentOutput::Implement(ImplementOutput {
                        claim: AgentClaim::Done,
                        summary: "done".to_string(),
                        plain_summary: "it works".to_string(),
                        evidence: Vec::new(),
                        questions: Vec::new(),
                        discovered: Vec::new(),
                    }),
                    Role::Perform => AgentOutput::Perform(PerformOutput {
                        claim: AgentClaim::Done,
                        summary: "done".to_string(),
                        plain_summary: "it works".to_string(),
                        artifacts: vec![artifact.clone()],
                        questions: Vec::new(),
                        discovered: Vec::new(),
                    }),
                    Role::Diagnose => AgentOutput::Diagnose(DiagnoseOutput::Rewrite {
                        why: "the request was unclear".to_string(),
                        body: "a clearer request".to_string(),
                        criteria: command_criterion(),
                        effort: None,
                    }),
                    Role::Review => AgentOutput::Review(ReviewOutput {
                        findings: Vec::new(),
                    }),
                    Role::Intake => AgentOutput::Intake(IntakeOutput::Ask {
                        questions: vec![yes_or_no()],
                    }),
                    Role::Onboard => AgentOutput::Onboard(OnboardOutput {
                        image: "toy:1".to_string(),
                        setup: Vec::new(),
                        checks: Vec::new(),
                        notes: "No checks were found.".to_string(),
                    }),
                };
                let head = (agent.role == Role::Implement).then(|| Head {
                    sha: CommitSha::parse(&hex(n)).unwrap(),
                    tree: TreeHash::parse(&hex(n + 1000)).unwrap(),
                    patch_id: PatchId::parse(&hex(n + 2000)).unwrap(),
                    base: agent
                        .workspace
                        .as_ref()
                        .map_or_else(CommitSha::zero, |w| w.base.clone()),
                });
                Report::Agent(Box::new(AgentReport {
                    end: AgentEnd::Finished,
                    result: Some(result),
                    invalid: Vec::new(),
                    head,
                    cost,
                    tokens_in: 10,
                    tokens_out: 10,
                    inputs_opened: Vec::new(),
                    inputs_offered: Vec::new(),
                    notes_cut: false,
                    files: vec![OutputFile {
                        blob: BlobHash::of(artifact.as_bytes()),
                        name: artifact,
                    }],
                    usage: Vec::new(),
                    cost_known: true,
                }))
            }
            Work::Command(c) => Report::Command {
                exit_code: 0,
                outputs: c
                    .outputs
                    .iter()
                    .map(|name| OutputFile {
                        name: name.clone(),
                        blob: BlobHash::of(name.as_bytes()),
                    })
                    .collect(),
            },
            Work::Verify(v) => {
                let mut facts = passing_facts_for(&v.input);
                if v.workspace.merge_base_first {
                    facts.update = Some(BaseUpdate::Merged(Head {
                        sha: CommitSha::parse(&hex(n + 5000)).unwrap(),
                        tree: TreeHash::parse(&hex(n + 6000)).unwrap(),
                        patch_id: PatchId::parse(&hex(n + 7000)).unwrap(),
                        base: v.workspace.base.clone(),
                    }));
                }
                Report::Verify(facts)
            }
            Work::Probe(p) => Report::Probe(passing_rows(p)),
            Work::MergeCandidate(m) => Report::MergeCandidate(MergeReport::Candidate {
                commit: CommitSha::parse(&hex(n + 3000)).unwrap(),
                tree: TreeHash::parse(&hex(n + 4000)).unwrap(),
                base: m.onto.clone(),
                facts: Box::new(passing_facts_for(&m.input)),
            }),
        }
    }

    /// The adapters' part: every effect the kernel queued is executed, and its result is
    /// applied. A merge succeeds unless `merge_script` says what the forge answers; a forge
    /// that says the base moved has moved it.
    pub fn settle_effects(&mut self) {
        use crate::model::effect::{EffectKind, EffectState};
        let pending: Vec<_> = self
            .state
            .effects()
            .values()
            .filter(|e| e.state == EffectState::Pending)
            .map(|e| match &e.kind {
                EffectKind::ForgeMerge(request) => (e.id, Some(request.project().clone())),
                EffectKind::ForgeOpenChange { .. }
                | EffectKind::ForgeCloseChange { .. }
                | EffectKind::KeepCommit { .. }
                | EffectKind::ForgePostStatus { .. }
                | EffectKind::WorkspaceRemove { .. }
                | EffectKind::ServiceStart { .. }
                | EffectKind::ProgramInstall { .. }
                | EffectKind::ServiceStop { .. }
                | EffectKind::ModuleEvent { .. } => (e.id, None),
            })
            .collect();
        for (effect, merge) in pending {
            let result = match merge {
                Some(_) if !self.merge_script.is_empty() => self.merge_script.remove(0),
                Some(_) => EffectResult::Merged,
                None => EffectResult::Done,
            };
            if let (Some(project), EffectResult::BaseMoved) = (merge, &result) {
                let n = self.next_counter() + 5_000;
                self.send(Command::MainMoved {
                    project,
                    sha: CommitSha::parse(&hex(n)).unwrap(),
                    tree: TreeHash::parse(&hex(n + 1)).unwrap(),
                });
            }
            self.send(Command::EffectDone { effect, result });
        }
    }

    /// Plays the runner: every round ticks half a minute on, claims, and reports what
    /// `decide` says for each assignment (a success when it says nothing).
    pub fn drive(
        &mut self,
        runner: &RunnerId,
        rounds: u32,
        mut decide: impl FnMut(&mut World, &Assignment) -> Option<Report>,
    ) {
        for _ in 0..rounds {
            self.pass(Span::from_secs(30));
            self.send(Command::Tick);
            for a in self.claim(runner) {
                let report = match decide(self, &a) {
                    Some(report) => report,
                    None => self.ok_report(&a.work, Money::ZERO),
                };
                self.report(runner, a.attempt, report);
            }
            self.settle_effects();
        }
    }

    /// Claims, runs everything claimed to success, and ticks, until nothing is left to do
    /// or `rounds` run out. Returns how many assignments were played.
    pub fn run_to_quiet(&mut self, runner: &RunnerId, rounds: u32) -> usize {
        use crate::model::effect::EffectState;
        let mut played = 0;
        for _ in 0..rounds {
            self.tick();
            let list = self.claim(runner);
            let quiet = |w: &World| {
                w.state.attempts().values().all(|a| !a.is_live())
                    && w.state.runs().values().all(|r| r.state.is_terminal())
                    && w.state
                        .effects()
                        .values()
                        .all(|e| e.state != EffectState::Pending)
            };
            if list.is_empty() && quiet(self) {
                break;
            }
            for a in list {
                let report = self.ok_report(&a.work, Money::ZERO);
                self.report(runner, a.attempt, report);
                played += 1;
            }
            self.settle_effects();
        }
        played
    }
}

// ------------------------------------------------------------- scripted runner parts

use crate::manifest::{Gate, GateNetwork, Manifest};
use crate::model::effect::EffectResult;
use crate::output::{Finding, FindingKind};
use crate::types::{GateId, GateStage, TestName};
use crate::verify_plan::{GateFacts, GateRun};

/// A manifest with one gate in each stage: `lint` (fast), `tests` (full), `integration` (merge).
pub(crate) fn gated_manifest(key: &str) -> Manifest {
    let mut manifest = Manifest::default_for(&ProjectKey::parse(key).unwrap());
    for (id, stage) in [
        ("lint", GateStage::Fast),
        ("tests", GateStage::Full),
        ("integration", GateStage::Merge),
    ] {
        manifest.gates.push(Gate {
            id: GateId::parse(id).unwrap(),
            stage,
            run: format!("run-{id}"),
            timeout: Span::from_minutes(5),
            junit: None,
            network: GateNetwork::None,
        });
    }
    manifest
}

pub(crate) fn test_name(name: &str) -> TestName {
    TestName::parse(name).unwrap()
}

pub(crate) fn gate_run(pass: bool, failing: &[&str]) -> GateRun {
    GateRun {
        pass,
        failing_tests: failing.iter().map(|t| test_name(t)).collect(),
        reused: false,
    }
}

/// A gate that failed on `failing`; `rerun` and `base` are the results of the sorting runs.
pub(crate) fn failing_gate(
    gate: &str,
    failing: &[&str],
    rerun: Option<bool>,
    base: Option<bool>,
) -> GateFacts {
    GateFacts {
        gate: GateId::parse(gate).unwrap(),
        first: gate_run(false, failing),
        rerun: rerun.map(|pass| gate_run(pass, if pass { &[] } else { failing })),
        base: base.map(|pass| gate_run(pass, if pass { &[] } else { failing })),
        on_base: None,
        excused: false,
    }
}

pub(crate) fn facts_with(gates: Vec<GateFacts>, changed: &[&str]) -> VerifyFacts {
    VerifyFacts {
        diff: Some(DiffFacts {
            empty: false,
            changed_tests: changed.iter().map(|t| test_name(t)).collect(),
        }),
        gates,
        ..VerifyFacts::default()
    }
}

pub(crate) fn finding(claim: &str, evidence: &str) -> Finding {
    Finding {
        kind: FindingKind::Defect,
        blocking: true,
        file: Some("src/a.rs".to_string()),
        line: Some(7),
        claim: claim.to_string(),
        evidence: evidence.to_string(),
        class: None,
    }
}

pub(crate) fn agent_report(result: Option<AgentOutput>, head: Option<Head>) -> Report {
    Report::Agent(Box::new(AgentReport {
        end: AgentEnd::Finished,
        result,
        invalid: Vec::new(),
        head,
        cost: Money::ZERO,
        tokens_in: 1,
        tokens_out: 1,
        inputs_opened: Vec::new(),
        inputs_offered: Vec::new(),
        notes_cut: false,
        files: Vec::new(),
        usage: Vec::new(),
        cost_known: true,
    }))
}

pub(crate) fn review_report(findings: Vec<Finding>) -> Report {
    agent_report(Some(AgentOutput::Review(ReviewOutput { findings })), None)
}

pub(crate) fn diagnose_report(output: DiagnoseOutput) -> Report {
    agent_report(Some(AgentOutput::Diagnose(output)), None)
}

/// A report of an agent that ended this way and left nothing.
pub(crate) fn ended(end: AgentEnd) -> Report {
    Report::Agent(Box::new(AgentReport {
        end,
        result: None,
        invalid: Vec::new(),
        head: None,
        cost: Money::ZERO,
        tokens_in: 0,
        tokens_out: 0,
        inputs_opened: Vec::new(),
        notes_cut: false,
        inputs_offered: Vec::new(),
        files: Vec::new(),
        usage: Vec::new(),
        cost_known: true,
    }))
}

/// The name of the step an assignment is for.
/// Every command of a probe passed.
fn passing_rows(work: &crate::command::ProbeWork) -> Vec<ProbeRow> {
    let setup = work.env.setup.iter().map(|run| (run, true));
    let checks = work.checks.iter().map(|run| (run, false));
    setup
        .chain(checks)
        .map(|(run, setup)| ProbeRow {
            run: run.clone(),
            setup,
            answer: ProbeAnswer::Passed,
        })
        .collect()
}

pub(crate) fn kind_of(a: &Assignment) -> &'static str {
    match &a.work {
        Work::Agent(agent) => match agent.role {
            Role::Implement => "implement",
            Role::Review => "review",
            Role::Diagnose => "diagnose",
            Role::Perform => "perform",
            Role::Intake => "intake",
            Role::Onboard => "onboard",
        },
        Work::Command(_) => "command",
        Work::Verify(_) => "verify",
        Work::MergeCandidate(_) => "merge",
        Work::Probe(_) => "probe",
    }
}

impl World {
    /// A project with the gated manifest.
    pub fn gated_project(&mut self, id: &str, key: &str) -> ProjectId {
        let project = ProjectId::parse(id).unwrap();
        let reply = self.send(Command::AddProject(Box::new(NewProject {
            id: project.clone(),
            key: ProjectKey::parse(key).unwrap(),
            name: id.to_string(),
            forge: ForgeId::parse("local").unwrap(),
            remote: None,
            default_branch: None,
            kernel_project: false,
            folder: None,
            manifest: Some(gated_manifest(key)),
        })));
        assert_eq!(reply, Reply::Done);
        project
    }

    /// Ticks (half a minute at a time) and claims until the runner is given work; returns the
    /// first assignment.
    pub fn next_work(&mut self, runner: &RunnerId) -> Assignment {
        for _ in 0..200 {
            self.pass(Span::from_secs(30));
            self.send(Command::Tick);
            let mut list = self.claim(runner);
            if !list.is_empty() {
                return list.remove(0);
            }
        }
        panic!("no work was offered");
    }

    /// Plays one ticket with every step a success until `stop` says the next assignment is
    /// the one to look at; returns that assignment, not yet reported.
    pub fn play_until(&mut self, runner: &RunnerId, stop: &str) -> Assignment {
        for _ in 0..40 {
            let a = self.next_work(runner);
            if kind_of(&a) == stop {
                return a;
            }
            let report = self.ok_report(&a.work, Money::ZERO);
            self.report(runner, a.attempt, report);
            self.settle_effects();
        }
        panic!("never reached {stop}");
    }
}

/// What a runner that finds every gate green reports for the gates it was asked to run.
pub(crate) fn passing_facts_for(input: &crate::verify_plan::VerifyInput) -> VerifyFacts {
    VerifyFacts {
        gates: input
            .gates
            .iter()
            .map(|def| GateFacts {
                gate: def.gate.id.clone(),
                first: gate_run(true, &[]),
                rerun: None,
                base: None,
                on_base: None,
                excused: false,
            })
            .collect(),
        ..pass_facts()
    }
}

/// Facts in which `gate` failed on `tests`; `rerun` and `base` are how it went when run again
/// and on the base. A fail again with the base passing is the work's fault; a pass on the rerun
/// is a flake; a fail on the base too is a broken base.
pub(crate) fn failing_facts(
    input: &crate::verify_plan::VerifyInput,
    gate: &str,
    tests: &[&str],
    rerun: bool,
    base: bool,
) -> VerifyFacts {
    let mut facts = passing_facts_for(input);
    let bad = failing_gate(gate, tests, Some(rerun), Some(base));
    for g in &mut facts.gates {
        if g.gate == bad.gate {
            *g = bad.clone();
        }
    }
    facts
}

/// A world with one project that has all three gates, and one runner with room.
pub(crate) fn rig() -> (World, ProjectId, RunnerId) {
    let mut w = World::new();
    let p = w.gated_project("app", "APP");
    let r = w.runner("r1", 8);
    (w, p, r)
}

pub(crate) fn refusal(reply: &Reply) -> RefusalCode {
    let Reply::Refused(r) = reply else {
        panic!("expected a refusal, got {reply:?}");
    };
    r.code
}

pub(crate) fn event_kinds(w: &mut World) -> Vec<String> {
    let events = w.state.take_changes().events;
    events.into_iter().map(|e| e.kind).collect()
}
