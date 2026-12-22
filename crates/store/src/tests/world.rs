//! A small world for the store's tests: a state, a clock, a store, and the parts around the
//! engine played by hand (a person, a runner, the forge). Every command is applied to the
//! state and the changes it names are persisted at once, as the engine will do.

use crate::persist::{Idempotency, ReplayRow};
use crate::store::{Durability, Options, Store};
use domain::apply::apply;
use domain::command::{
    AccountReading, AgentEnd, AgentReport, Assignment, Command, Head, MergeReport, NewCredential,
    NewKind, NewProject, NewRunner, NewTicket, OutputFile, ProbeOutcome, ProbeSubject, Reply,
    Report, Work,
};
use domain::invariants;
use domain::manifest::{Gate, GateNetwork, Manifest};
use domain::model::account::{Reading, UsageWindow};
use domain::model::attempt::EnvDetail;
use domain::model::effect::{EffectResult, EffectState};
use domain::model::infra::ExecMode;
use domain::model::ticket::TicketKind;
use domain::output::{
    AgentClaim, AgentOutput, Criterion, DiagnoseOutput, Finding, FindingKind, ImplementOutput,
    PerformOutput, ReviewOutput,
};
use domain::state::State;
use domain::time::{Money, Span, Time};
use domain::types::{
    AccountId, BlobHash, CommitSha, ForgeId, GateId, GateStage, PatchId, ProjectId, ProjectKey,
    Role, RunnerId, TicketId, TreeHash,
};
use domain::verify_plan::{DiffFacts, GateFacts, GateRun, VerifyFacts, VerifyInput};
use std::path::Path;

pub(crate) fn temp_root(name: &str) -> std::path::PathBuf {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut dir = std::env::temp_dir();
    dir.push(format!(
        "{}-store-{name}-{}-{n}",
        domain::names::PRODUCT,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(crate) fn fast() -> Options {
    Options {
        durability: Durability::Off,
        migrate_at: None,
    }
}

pub(crate) fn hex(n: u64) -> String {
    format!("{n:040x}")
}

pub(crate) struct World {
    pub state: State,
    pub store: Store,
    pub now: Time,
    pub tick: u64,
    pub counter: u64,
    pub merge_script: Vec<EffectResult>,
    /// Every command that went through, so a test can say what it covered.
    pub sent: u64,
}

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

pub(crate) fn command_criterion() -> Vec<Criterion> {
    vec![Criterion::Command {
        run: "true".to_string(),
        says: "it passes".to_string(),
    }]
}

fn gate_run(pass: bool) -> GateRun {
    GateRun {
        pass,
        failing_tests: Vec::new(),
        reused: false,
    }
}

pub(crate) fn facts_for(input: &VerifyInput, failing_gate: Option<&str>) -> VerifyFacts {
    VerifyFacts {
        diff: Some(DiffFacts {
            empty: false,
            changed_tests: Vec::new(),
        }),
        gates: input
            .gates
            .iter()
            .map(|def| {
                let bad = failing_gate == Some(def.gate.id.as_str());
                GateFacts {
                    gate: def.gate.id.clone(),
                    first: gate_run(!bad),
                    rerun: bad.then(|| gate_run(false)),
                    base: bad.then(|| gate_run(true)),
                    on_base: None,
                    excused: false,
                }
            })
            .collect(),
        ..VerifyFacts::default()
    }
}

impl World {
    pub fn new(root: &Path) -> World {
        let store = Store::open(root, fast()).unwrap();
        World {
            state: store.load().unwrap(),
            store,
            now: Time::from_millis(1_800_000_000_000),
            tick: 0,
            counter: 1,
            merge_script: Vec::new(),
            sent: 0,
        }
    }

    /// Applies a command, checks the invariants and writes what it did to the store.
    pub fn send(&mut self, command: Command) -> Reply {
        let text = serde_json::to_string(&command).unwrap();
        let reply = apply(&mut self.state, command, self.now);
        let broken = invariants::check(&self.state);
        assert!(broken.is_empty(), "invariants broke: {broken:?}");
        let changes = self.state.take_changes();
        self.tick += 1;
        let replay = ReplayRow {
            tick: self.tick,
            at: self.now,
            input: text,
        };
        let key = Idempotency {
            key: format!("k-{}", self.tick),
            request: format!("r-{}", self.tick),
            at: self.now,
            response: format!("{reply:?}"),
        };
        self.store
            .persist(&changes, &self.state, Some(&replay), Some(&key))
            .unwrap();
        self.sent += 1;
        reply
    }

    pub fn pass(&mut self, span: Span) {
        self.now = self.now.plus(span);
    }

    pub fn tick_once(&mut self) {
        self.pass(Span::from_secs(30));
        self.send(Command::Tick);
    }

    pub fn project(&mut self, id: &str, key: &str) -> ProjectId {
        let project = ProjectId::parse(id).unwrap();
        self.send(Command::AddProject(Box::new(NewProject {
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
        project
    }

    pub fn runner(&mut self, id: &str, capacity: u32) -> RunnerId {
        let runner = RunnerId::parse(id).unwrap();
        self.send(Command::RunnerRegister(NewRunner {
            id: runner.clone(),
            labels: vec!["linux".to_string()],
            capacity,
            modes: vec![ExecMode::Container],
            holds_credentials: false,
        }));
        runner
    }

    pub fn ticket(&mut self, project: &ProjectId, title: &str) -> Option<TicketId> {
        let new = NewTicket::change(project.clone(), title, command_criterion());
        match self.send(Command::CreateTicket(Box::new(new))) {
            Reply::Created(id) => Some(id),
            Reply::Done
            | Reply::Duplicate(_)
            | Reply::Late(_)
            | Reply::RunStarted(_)
            | Reply::Drafted(_)
            | Reply::Imported { .. }
            | Reply::Assignments(_)
            | Reply::Cancellations(_)
            | Reply::Refused(_) => None,
        }
    }

    pub fn task(&mut self, project: &ProjectId, title: &str) -> Option<TicketId> {
        let mut new = NewTicket::change(project.clone(), title, Vec::new());
        new.kind = NewKind::Task {
            review: false,
            artifact: "notes.md".to_string(),
        };
        match self.send(Command::CreateTicket(Box::new(new))) {
            Reply::Created(id) => Some(id),
            Reply::Done
            | Reply::Duplicate(_)
            | Reply::Late(_)
            | Reply::RunStarted(_)
            | Reply::Drafted(_)
            | Reply::Imported { .. }
            | Reply::Assignments(_)
            | Reply::Cancellations(_)
            | Reply::Refused(_) => None,
        }
    }

    /// Stores or removes the credential of the account `main`.
    pub fn credential(&mut self, set: bool) {
        let name = "runtime.main.api_key".to_string();
        self.send(if set {
            Command::CredentialSet(Box::new(NewCredential {
                name,
                kind: "api_key".to_string(),
                subject: ProbeSubject::Account(AccountId::parse("main").unwrap()),
                fingerprint: "c0ffee".to_string(),
                expires_at: None,
                revoke_hint: "the keys page".to_string(),
            }))
        } else {
            Command::CredentialRemoved { name }
        });
    }

    pub fn probe(&mut self, ok: bool) {
        let subject = ProbeSubject::Account(AccountId::parse("main").unwrap());
        let epoch = self.state.probe_epoch(&subject);
        self.send(Command::CredentialProbe {
            subject,
            epoch,
            outcome: if ok {
                ProbeOutcome::Passed
            } else {
                ProbeOutcome::Rejected
            },
        });
    }

    pub fn usage(&mut self, account: &str, percent: u32) {
        let resets = self.now.plus(Span::from_hours(3));
        self.send(Command::UsageReading(AccountReading {
            account: AccountId::parse(account).unwrap(),
            reading: Reading::Windows(vec![UsageWindow {
                name: "5h".to_string(),
                percent,
                resets,
            }]),
        }));
    }

    fn next(&mut self) -> u64 {
        self.counter += 1;
        self.counter
    }

    pub fn claim(&mut self, runner: &RunnerId) -> Vec<Assignment> {
        match self.send(Command::RunnerClaim {
            runner: runner.clone(),
        }) {
            Reply::Assignments(list) => list,
            Reply::Done
            | Reply::Created(_)
            | Reply::Duplicate(_)
            | Reply::Late(_)
            | Reply::RunStarted(_)
            | Reply::Drafted(_)
            | Reply::Imported { .. }
            | Reply::Cancellations(_)
            | Reply::Refused(_) => Vec::new(),
        }
    }

    /// What the runner reports for an assignment. `how` picks a kind of failure (0 is a success).
    pub fn report_for(&mut self, work: &Work, cost: Money, how: u8) -> Report {
        let n = self.next();
        match work {
            Work::Agent(agent) => {
                if how == 1 {
                    return Report::Infra(EnvDetail::RunnerLost);
                }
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
                    Role::Review | Role::Intake | Role::Onboard => {
                        let findings = if how == 2 {
                            vec![Finding {
                                kind: FindingKind::Defect,
                                blocking: true,
                                file: None,
                                line: None,
                                claim: "it breaks".to_string(),
                                evidence: "it did".to_string(),
                                class: None,
                            }]
                        } else {
                            Vec::new()
                        };
                        AgentOutput::Review(ReviewOutput { findings })
                    }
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
                let blob = BlobHash::of(artifact.as_bytes());
                Report::Agent(Box::new(AgentReport {
                    end: AgentEnd::Finished,
                    result: Some(result),
                    invalid: Vec::new(),
                    head,
                    cost,
                    tokens_in: 10 + n,
                    tokens_out: 20,
                    inputs_opened: Vec::new(),
                    inputs_offered: Vec::new(),
                    notes_cut: false,
                    files: vec![OutputFile {
                        blob,
                        name: artifact,
                    }],
                    usage: Vec::new(),
                    cost_known: true,
                }))
            }
            Work::Command(c) => Report::Command {
                exit_code: i32::from(how == 1),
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
                let bad = (how == 3).then_some("tests");
                Report::Verify(facts_for(&v.input, bad))
            }
            Work::Probe(_) => Report::Probe(Vec::new()),
            Work::MergeCandidate(m) => Report::MergeCandidate(MergeReport::Candidate {
                commit: CommitSha::parse(&hex(n + 3000)).unwrap(),
                tree: TreeHash::parse(&hex(n + 4000)).unwrap(),
                base: m.onto.clone(),
                facts: Box::new(facts_for(&m.input, None)),
            }),
        }
    }

    /// The adapters' part: every pending effect is executed and its result applied.
    pub fn settle_effects(&mut self) {
        use domain::model::effect::EffectKind;
        let pending: Vec<_> = self
            .state
            .effects()
            .values()
            .filter(|e| e.state == EffectState::Pending)
            .map(|e| (e.id, matches!(e.kind, EffectKind::ForgeMerge(_))))
            .collect();
        for (effect, is_merge) in pending {
            let result = if !is_merge {
                EffectResult::Done
            } else if self.merge_script.is_empty() {
                EffectResult::Merged
            } else {
                self.merge_script.remove(0)
            };
            self.send(Command::EffectDone { effect, result });
        }
    }

    /// One round of the runner: tick, claim, report what `how` says, settle effects.
    pub fn round(&mut self, runner: &RunnerId, how: u8) {
        self.tick_once();
        for a in self.claim(runner) {
            let report = self.report_for(
                &a.work,
                Money::from_micros(1_000 + self.counter as i64),
                how,
            );
            self.send(Command::RunnerReport {
                runner: runner.clone(),
                attempt: a.attempt,
                report: Box::new(report),
            });
        }
        self.settle_effects();
    }

    /// The state read back from the store.
    pub fn reloaded(&self) -> State {
        self.store.load().unwrap()
    }
}

/// Two states as their JSON: byte-identical or not.
pub(crate) fn same_bytes(a: &State, b: &State) -> bool {
    serde_json::to_string(a).unwrap() == serde_json::to_string(b).unwrap()
}

/// Looks at the open file, for tests only.
impl Store {
    pub(crate) fn pragmas(&self) -> crate::error::Result<(String, i64, i64, i64)> {
        let journal: String = self
            .conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        let sync: i64 = self
            .conn
            .query_row("PRAGMA synchronous", [], |r| r.get(0))?;
        let keys: i64 = self
            .conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
        let busy: i64 = self
            .conn
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))?;
        Ok((journal, sync, keys, busy))
    }

    pub(crate) fn migration_names(&self) -> crate::error::Result<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM schema_migrations ORDER BY version")?;
        let names = stmt
            .query_map([], |r| r.get(0))?
            .collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(names)
    }

    pub(crate) fn counts(&self, table: &str) -> crate::error::Result<i64> {
        Ok(self
            .conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?)
    }
}
