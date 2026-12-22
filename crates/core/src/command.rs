//! Everything that can happen to the state, as data: commands in, a reply out. Commands
//! are recorded for replay and assignments travel to runners as JSON, so all of it is serde.
//! The runner contract (assignments and reports) is defined here (spec 03 section 6).

use crate::manifest::{Env, Manifest, Problem};
use crate::model::account::Reading;
use crate::model::attempt::{EnvDetail, Markers};
use crate::model::effect::EffectResult;
use crate::model::infra::{ExecMode, IncidentKind, ReplayRange};
use crate::model::ticket::Assignee;
use crate::output::{AgentOutput, Criterion, Finding};
use crate::policy::Policy;
use crate::time::{Money, Span, Time};
use crate::types::{
    AccountId, AttemptId, BlobHash, CommitSha, EffectId, ForgeId, IncidentId, Network, PatchId,
    PipelineRef, Priority, Profile, ProjectId, ProjectKey, Role, RunId, RunnerId, ScheduleId,
    ServiceId, StepId, TicketId, TreeHash,
};
use crate::verify_plan::{VerifyFacts, VerifyInput};
use serde::{Deserialize, Serialize};

// ------------------------------------------------------------------ replies

/// Why a command was refused. The code is stable: callers match on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusalCode {
    UnknownProject,
    UnknownTicket,
    UnknownRun,
    UnknownStep,
    UnknownAttempt,
    UnknownRunner,
    UnknownEffect,
    UnknownIncident,
    UnknownService,
    UnknownSchedule,
    UnknownPipeline,
    ProjectExists,
    /// The request does not meet the definition of ready.
    NotReady,
    InvalidManifest,
    InvalidPolicy,
    InvalidRequest,
    /// The command is not allowed in the thing's current state.
    WrongState,
    NotAQuestion,
    BadAnswer,
    NotAnApproval,
    /// A report from a runner that does not hold the attempt.
    WrongRunner,
    /// A duplicate or late report for an attempt that already finished.
    AttemptFinished,
    /// The report is of another kind than the work that was assigned.
    ReportMismatch,
    /// The state disagrees with itself; recorded, not crashed on.
    Inconsistent,
}

impl RefusalCode {
    pub const ALL: &'static [RefusalCode] = &[
        RefusalCode::UnknownProject,
        RefusalCode::UnknownTicket,
        RefusalCode::UnknownRun,
        RefusalCode::UnknownStep,
        RefusalCode::UnknownAttempt,
        RefusalCode::UnknownRunner,
        RefusalCode::UnknownEffect,
        RefusalCode::UnknownIncident,
        RefusalCode::UnknownService,
        RefusalCode::UnknownSchedule,
        RefusalCode::UnknownPipeline,
        RefusalCode::ProjectExists,
        RefusalCode::NotReady,
        RefusalCode::InvalidManifest,
        RefusalCode::InvalidPolicy,
        RefusalCode::InvalidRequest,
        RefusalCode::WrongState,
        RefusalCode::NotAQuestion,
        RefusalCode::BadAnswer,
        RefusalCode::NotAnApproval,
        RefusalCode::WrongRunner,
        RefusalCode::AttemptFinished,
        RefusalCode::ReportMismatch,
        RefusalCode::Inconsistent,
    ];

    /// The stable text of the code, as the API and logs show it.
    pub fn as_str(self) -> &'static str {
        match self {
            RefusalCode::UnknownProject => "unknown_project",
            RefusalCode::UnknownTicket => "unknown_ticket",
            RefusalCode::UnknownRun => "unknown_run",
            RefusalCode::UnknownStep => "unknown_step",
            RefusalCode::UnknownAttempt => "unknown_attempt",
            RefusalCode::UnknownRunner => "unknown_runner",
            RefusalCode::UnknownEffect => "unknown_effect",
            RefusalCode::UnknownIncident => "unknown_incident",
            RefusalCode::UnknownService => "unknown_service",
            RefusalCode::UnknownSchedule => "unknown_schedule",
            RefusalCode::UnknownPipeline => "unknown_pipeline",
            RefusalCode::ProjectExists => "project_exists",
            RefusalCode::NotReady => "not_ready",
            RefusalCode::InvalidManifest => "invalid_manifest",
            RefusalCode::InvalidPolicy => "invalid_policy",
            RefusalCode::InvalidRequest => "invalid_request",
            RefusalCode::WrongState => "wrong_state",
            RefusalCode::NotAQuestion => "not_a_question",
            RefusalCode::BadAnswer => "bad_answer",
            RefusalCode::NotAnApproval => "not_an_approval",
            RefusalCode::WrongRunner => "wrong_runner",
            RefusalCode::AttemptFinished => "attempt_finished",
            RefusalCode::ReportMismatch => "report_mismatch",
            RefusalCode::Inconsistent => "inconsistent",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub code: RefusalCode,
    /// A sentence a person can read.
    pub message: String,
}

impl Refusal {
    pub fn new(code: RefusalCode, message: impl Into<String>) -> Refusal {
        Refusal {
            code,
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Done,
    Created(TicketId),
    /// The request was a near-duplicate; this is the existing ticket.
    Duplicate(TicketId),
    RunStarted(RunId),
    Imported {
        created: Vec<TicketId>,
        duplicates: Vec<TicketId>,
    },
    Assignments(Vec<Assignment>),
    /// Attempts the runner must stop and remove (the answer to a heartbeat).
    Cancellations(Vec<AttemptId>),
    Refused(Refusal),
}

// ----------------------------------------------------------------- commands

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewProject {
    pub id: ProjectId,
    pub key: ProjectKey,
    pub name: String,
    pub forge: ForgeId,
    pub remote: Option<String>,
    pub default_branch: Option<String>,
    pub kernel_project: bool,
    pub folder: Option<String>,
    /// The manifest found in the repository; without one the project gets the default.
    pub manifest: Option<Manifest>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewKind {
    Change,
    Task {
        artifact: String,
        /// A reviewer reads the result before it is published.
        review: bool,
    },
    Question {
        options: Vec<String>,
        recommended: usize,
        deadline: Option<Time>,
        reversible: bool,
        /// The ticket that waits for the answer.
        asked_by: Option<TicketId>,
    },
    Todo,
}

/// A request to make a ticket, before the kernel has given it an id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTicket {
    pub project: ProjectId,
    pub kind: NewKind,
    pub title: String,
    pub body: String,
    pub criteria: Vec<Criterion>,
    pub priority: Priority,
    pub profile: Profile,
    pub deps: Vec<TicketId>,
    pub parent: Option<TicketId>,
    pub discovered_from: Option<TicketId>,
    pub assignee: Assignee,
    pub path_hints: Vec<String>,
    pub plain_summary: String,
    /// An environment-repair ticket: ranks above its priority peers.
    pub repair: bool,
}

impl NewTicket {
    /// A change ticket with the given criteria and every other part at its default.
    pub fn change(project: ProjectId, title: &str, criteria: Vec<Criterion>) -> NewTicket {
        NewTicket {
            project,
            kind: NewKind::Change,
            title: title.to_string(),
            body: String::new(),
            criteria,
            priority: Priority::P2,
            profile: Profile::Standard,
            deps: Vec::new(),
            parent: None,
            discovered_from: None,
            assignee: Assignee::Agent,
            path_hints: Vec::new(),
            plain_summary: String::new(),
            repair: false,
        }
    }

    /// The definition of ready, as far as the value alone can say (spec 04 section 1).
    pub fn problems(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        let mut add = |path: &str, message: &str| {
            out.push(Problem {
                path: path.to_string(),
                message: message.to_string(),
            })
        };
        if self.title.trim().is_empty() {
            add("title", "must not be empty");
        }
        match &self.kind {
            NewKind::Change => {
                if !self.criteria.iter().any(Criterion::machine_checked) {
                    add(
                        "criteria",
                        "a change needs at least one criterion of kind command or test",
                    );
                }
            }
            NewKind::Task { artifact, .. } => {
                if artifact.trim().is_empty() {
                    add("artifact", "a task names the artifact it produces");
                }
            }
            NewKind::Question {
                options,
                recommended,
                ..
            } => {
                if options.len() < 2 {
                    add("options", "a question has at least two options");
                }
                if *recommended >= options.len() {
                    add("recommended", "must be one of the options");
                }
            }
            NewKind::Todo => {}
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewRunner {
    pub id: RunnerId,
    pub labels: Vec<String>,
    pub capacity: u32,
    pub modes: Vec<ExecMode>,
}

/// What a credential probe was about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeSubject {
    Account(AccountId),
    Forge(ForgeId),
}

/// A usage reading for an account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountReading {
    pub account: AccountId,
    pub reading: Reading,
}

/// An incident the engine found and asks the state to record (spec 04 sections 13 and 14).
/// This command is the only way an incident the engine found gets into the state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewIncident {
    pub kind: IncidentKind,
    /// The same fingerprint while the incident is open is the same incident: it counts one
    /// more sighting.
    pub fingerprint: String,
    /// What happened, in words a beginner knows.
    pub summary: String,
    /// More to read for a person who wants it (what failed, how many times); may be empty.
    pub detail: String,
    /// What it names: tickets, runners, accounts, as text.
    pub subjects: Vec<String>,
    /// The ticks whose recorded inputs go with it, when the engine still holds them.
    pub ticks: Option<ReplayRange>,
}

/// The longest fingerprint, in bytes, that `RecordIncident` accepts.
pub(crate) const INCIDENT_FINGERPRINT_MAX: usize = 200;
/// The longest summary or detail, in bytes, that `RecordIncident` accepts.
pub(crate) const INCIDENT_TEXT_MAX: usize = 4_000;

/// `text` cut to at most `max` bytes, at the end of a letter, with a mark that it was cut.
fn clipped(text: String, max: usize) -> String {
    if text.len() <= max {
        return text;
    }
    let mark = "...";
    let mut end = max.saturating_sub(mark.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{mark}", &text[..end])
}

impl NewIncident {
    /// The same incident with its texts cut to what the command accepts, so that a long answer
    /// from the other side (a forge, a disk) cannot make the incident about it vanish.
    pub fn fitted(mut self) -> NewIncident {
        self.fingerprint = clipped(self.fingerprint, INCIDENT_FINGERPRINT_MAX);
        self.summary = clipped(self.summary, INCIDENT_TEXT_MAX);
        self.detail = clipped(self.detail, INCIDENT_TEXT_MAX);
        self
    }
}

/// Everything that can happen to the state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    // People and the API.
    AddProject(Box<NewProject>),
    SetManifest {
        project: ProjectId,
        manifest: Box<Manifest>,
    },
    CreateTicket(Box<NewTicket>),
    CancelTicket {
        ticket: TicketId,
    },
    AnswerQuestion {
        ticket: TicketId,
        choice: usize,
        note: String,
    },
    /// Un-park: try again, with a changed request when `body` or `criteria` is given.
    RestartTicket {
        ticket: TicketId,
        body: Option<String>,
        criteria: Option<Vec<Criterion>>,
    },
    Approve {
        step: StepId,
        approved: bool,
    },
    Pause,
    Resume,
    StartRun {
        project: ProjectId,
        pipeline: PipelineRef,
    },
    SetService {
        id: ServiceId,
        enabled: bool,
    },
    SetSchedule {
        id: ScheduleId,
        enabled: bool,
    },
    SetPolicy(Box<Policy>),
    ClearIncident {
        incident: IncidentId,
    },
    /// The engine found something wrong: records an incident, or one more sighting of the
    /// open one with the same fingerprint.
    RecordIncident(Box<NewIncident>),
    /// The ticks whose recorded inputs an incident that the state opened has captured.
    /// Changes nothing when the incident already has a range.
    CaptureReplay {
        incident: IncidentId,
        range: ReplayRange,
    },
    ImportBacklog {
        project: ProjectId,
        tickets: Vec<NewTicket>,
    },
    // Runners.
    RunnerRegister(NewRunner),
    RunnerClaim {
        runner: RunnerId,
    },
    RunnerHeartbeat {
        runner: RunnerId,
        progress: Vec<(AttemptId, Markers)>,
        running: Vec<AttemptId>,
    },
    RunnerReport {
        runner: RunnerId,
        attempt: AttemptId,
        report: Box<Report>,
    },
    // Adapters and meters.
    EffectDone {
        effect: EffectId,
        result: EffectResult,
    },
    MainMoved {
        project: ProjectId,
        sha: CommitSha,
        tree: TreeHash,
    },
    UsageReading(AccountReading),
    CredentialProbe {
        subject: ProbeSubject,
        ok: bool,
    },
    /// A health check of a service. `commit` says which instance was looked at, so that the
    /// old and the new instance of an `auto_deploy` can be told apart; none means the
    /// current one.
    ServiceObserved {
        service: ServiceId,
        healthy: bool,
        commit: Option<CommitSha>,
    },
    // The loop.
    Tick,
    /// Removes old spend, verdicts, gate results and evaluation cases (`policy.retention`),
    /// except those that open work, a running run or the budget window still needs. The engine
    /// sends it on a schedule; the removed rows come back from `take_changes` as `removed`.
    Prune,
    /// Hold a ready ticket for ever with no recorded reason, to prove the stall invariant fires.
    #[cfg(any(test, feature = "test-hooks"))]
    InjectStuckHold {
        ticket: TicketId,
    },
}

// -------------------------------------------------------------- assignments

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceMode {
    ReadOnly,
    ReadWrite,
}

/// The workspace a step works in: a git worktree on the ticket's branch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSpec {
    pub branch: String,
    pub base: CommitSha,
    /// The commit to check out (a read-only review or verify); `None` means the branch tip.
    pub checkout: Option<CommitSha>,
    pub mode: WorkspaceMode,
    /// Merge the base into the branch first (a conflict-resolution step).
    pub merge_base_first: bool,
}

/// How one criterion stood after `verify`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionResult {
    pub index: usize,
    pub passed: bool,
    pub detail: String,
}

/// The values for a brief's slots (spec 12 section 3); the runner renders the template.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefInputs {
    pub request_id: Option<TicketId>,
    pub title: String,
    pub body: String,
    pub criteria: Vec<Criterion>,
    pub criteria_results: Vec<CriterionResult>,
    pub base: Option<CommitSha>,
    pub head: Option<CommitSha>,
    pub previous_findings: Vec<Finding>,
    pub decided_by_tools: Vec<String>,
    pub fast_gate_commands: Vec<String>,
    pub full_gate_commands: Vec<String>,
    pub tasks: Vec<String>,
    pub notes: String,
    /// A project pipeline step's own instruction.
    pub step_brief: Option<String>,
    /// The artifacts the step declared as inputs, by name.
    pub inputs: Vec<OutputFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentWork {
    pub role: Role,
    pub profile: Profile,
    pub account: AccountId,
    pub model: String,
    pub max_turns: u32,
    pub workspace: Option<WorkspaceSpec>,
    pub brief: BriefInputs,
    pub network: Network,
    pub env: Env,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandWork {
    pub run: String,
    pub env: Env,
    pub network: Network,
    /// The artifacts the step declared as inputs, by name.
    pub inputs: Vec<OutputFile>,
    pub outputs: Vec<String>,
    pub workspace: Option<WorkspaceSpec>,
}

/// `verify`: the branch head against its base.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyWork {
    pub workspace: WorkspaceSpec,
    pub env: Env,
    pub input: VerifyInput,
}

/// The merge candidate: the change on top of `onto`, checked with the `merge` stage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeWork {
    pub branch: String,
    pub onto: CommitSha,
    pub env: Env,
    pub input: VerifyInput,
}

/// What a runner is asked to do. `publish` and `approval` steps are the kernel's own and
/// never reach a runner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    Agent(Box<AgentWork>),
    Command(Box<CommandWork>),
    Verify(Box<VerifyWork>),
    MergeCandidate(Box<MergeWork>),
}

impl Work {
    /// True when the runner keeps a workspace on the ticket's branch for this work.
    pub(crate) fn has_workspace(&self) -> bool {
        match self {
            Work::Agent(w) => w.workspace.is_some(),
            Work::Command(w) => w.workspace.is_some(),
            Work::Verify(_) => true,
            Work::MergeCandidate(_) => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub attempt: AttemptId,
    pub step: StepId,
    pub run: RunId,
    pub ticket: Option<TicketId>,
    pub project: ProjectId,
    pub lease_expires: Time,
    pub hard_deadline: Time,
    pub no_progress_timeout: Span,
    pub weight: u32,
    pub work: Work,
}

// ------------------------------------------------------------------ reports

/// How an agent run ended, as the runtime saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentEnd {
    Finished,
    UsageLimited { resets: Option<Time> },
    TimedOut { no_progress: bool },
    Crashed,
    CredentialRejected,
}

/// The commit an agent left the branch at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub sha: CommitSha,
    pub tree: TreeHash,
    pub patch_id: PatchId,
    pub base: CommitSha,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentReport {
    pub end: AgentEnd,
    pub result: Option<AgentOutput>,
    /// Reasons the result was refused by the parser, for the one hand-back.
    pub invalid: Vec<String>,
    pub head: Option<Head>,
    pub cost: Money,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub inputs_opened: Vec<String>,
    /// The files the result names, stored by the runner (a task's artifacts).
    pub files: Vec<OutputFile>,
    pub usage: Vec<AccountReading>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeReport {
    /// The change does not apply on `onto`.
    Conflict,
    Candidate {
        commit: CommitSha,
        tree: TreeHash,
        base: CommitSha,
        facts: Box<VerifyFacts>,
    },
}

/// A file a step produced or was given, named, with the blob that holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputFile {
    pub name: String,
    pub blob: BlobHash,
}

/// Raw facts from a runner. The kernel classifies them; a runner decides nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Report {
    Agent(Box<AgentReport>),
    Verify(VerifyFacts),
    MergeCandidate(MergeReport),
    Command {
        exit_code: i32,
        outputs: Vec<OutputFile>,
    },
    /// A failure the runner itself can see: `image_error`, `engine_error`, `timeout_infra`.
    Infra(EnvDetail),
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::manifest::tests::EXAMPLE;

    fn sha(c: char) -> String {
        c.to_string().repeat(40)
    }
    fn commit(c: char) -> CommitSha {
        CommitSha::parse(&sha(c)).unwrap()
    }
    fn project() -> ProjectId {
        ProjectId::parse("app").unwrap()
    }
    fn ticket() -> TicketId {
        TicketId::parse("APP-1").unwrap()
    }
    fn cmd_criterion() -> Criterion {
        Criterion::Command {
            run: "x".into(),
            says: "s".into(),
        }
    }

    fn manifest() -> Manifest {
        Manifest::parse(EXAMPLE).unwrap()
    }

    pub(crate) fn commands() -> Vec<Command> {
        let new_ticket = NewTicket::change(project(), "t", vec![cmd_criterion()]);
        vec![
            Command::AddProject(Box::new(NewProject {
                id: project(),
                key: ProjectKey::parse("APP").unwrap(),
                name: "App".into(),
                forge: ForgeId::parse("local").unwrap(),
                remote: Some("path".into()),
                default_branch: None,
                kernel_project: false,
                folder: None,
                manifest: Some(manifest()),
            })),
            Command::SetManifest {
                project: project(),
                manifest: Box::new(manifest()),
            },
            Command::CreateTicket(Box::new(new_ticket.clone())),
            Command::CancelTicket { ticket: ticket() },
            Command::AnswerQuestion {
                ticket: ticket(),
                choice: 1,
                note: "n".into(),
            },
            Command::RestartTicket {
                ticket: ticket(),
                body: Some("b".into()),
                criteria: Some(vec![cmd_criterion()]),
            },
            Command::Approve {
                step: StepId::new(4),
                approved: true,
            },
            Command::Pause,
            Command::Resume,
            Command::StartRun {
                project: project(),
                pipeline: PipelineRef::parse("scan").unwrap(),
            },
            Command::SetService {
                id: ServiceId::parse("web").unwrap(),
                enabled: true,
            },
            Command::SetSchedule {
                id: ScheduleId::parse("nightly").unwrap(),
                enabled: false,
            },
            Command::SetPolicy(Box::default()),
            Command::ClearIncident {
                incident: IncidentId::new(2),
            },
            Command::RecordIncident(Box::new(NewIncident {
                kind: IncidentKind::Environment,
                fingerprint: "outage:local".into(),
                summary: "s".into(),
                detail: "d".into(),
                subjects: vec!["forge/local".into()],
                ticks: Some(ReplayRange {
                    from_tick: 1,
                    to_tick: 4,
                }),
            })),
            Command::CaptureReplay {
                incident: IncidentId::new(2),
                range: ReplayRange {
                    from_tick: 1,
                    to_tick: 4,
                },
            },
            Command::ImportBacklog {
                project: project(),
                tickets: vec![new_ticket],
            },
            Command::RunnerRegister(NewRunner {
                id: RunnerId::parse("builtin").unwrap(),
                labels: vec!["docker".into()],
                capacity: 8,
                modes: vec![ExecMode::Container],
            }),
            Command::RunnerClaim {
                runner: RunnerId::parse("builtin").unwrap(),
            },
            Command::RunnerHeartbeat {
                runner: RunnerId::parse("builtin").unwrap(),
                progress: vec![(
                    AttemptId::new(1),
                    Markers {
                        log_bytes: 9,
                        workspace_changed: Some(Time::from_millis(3)),
                    },
                )],
                running: vec![AttemptId::new(1)],
            },
            Command::RunnerReport {
                runner: RunnerId::parse("builtin").unwrap(),
                attempt: AttemptId::new(1),
                report: Box::new(Report::Infra(EnvDetail::ImageError)),
            },
            Command::EffectDone {
                effect: EffectId::new(9),
                result: EffectResult::BaseMoved,
            },
            Command::MainMoved {
                project: project(),
                sha: commit('a'),
                tree: TreeHash::parse(&sha('b')).unwrap(),
            },
            Command::UsageReading(AccountReading {
                account: AccountId::scripted(),
                reading: Reading::Unknown,
            }),
            Command::CredentialProbe {
                subject: ProbeSubject::Forge(ForgeId::parse("local").unwrap()),
                ok: false,
            },
            Command::ServiceObserved {
                service: ServiceId::parse("web").unwrap(),
                healthy: true,
                commit: Some(commit('c')),
            },
            Command::Tick,
            Command::Prune,
            Command::InjectStuckHold { ticket: ticket() },
        ]
    }

    #[test]
    fn every_command_round_trips_through_json() {
        for command in commands() {
            let json = serde_json::to_string(&command).unwrap();
            assert_eq!(
                serde_json::from_str::<Command>(&json).unwrap(),
                command,
                "{json}"
            );
        }
    }

    #[test]
    fn replies_and_refusal_codes_round_trip() {
        let replies = vec![
            Reply::Done,
            Reply::Created(ticket()),
            Reply::Duplicate(ticket()),
            Reply::RunStarted(RunId::new(3)),
            Reply::Imported {
                created: vec![ticket()],
                duplicates: vec![],
            },
            Reply::Cancellations(vec![AttemptId::new(2)]),
            Reply::Refused(Refusal::new(
                RefusalCode::AttemptFinished,
                "that attempt already finished",
            )),
        ];
        for reply in replies {
            let json = serde_json::to_string(&reply).unwrap();
            assert_eq!(serde_json::from_str::<Reply>(&json).unwrap(), reply);
        }
    }

    #[test]
    fn refusal_codes_are_stable_unique_and_match_their_serde_form() {
        let mut seen = std::collections::BTreeSet::new();
        for code in RefusalCode::ALL {
            let text = code.as_str();
            assert!(seen.insert(text), "{text} twice");
            assert_eq!(serde_json::to_string(code).unwrap(), format!("\"{text}\""));
        }
        assert_eq!(seen.len(), RefusalCode::ALL.len());
    }

    #[test]
    fn assignments_and_reports_round_trip() {
        let env = manifest().env;
        let workspace = WorkspaceSpec {
            branch: "t/APP-1".into(),
            base: commit('a'),
            checkout: None,
            mode: WorkspaceMode::ReadWrite,
            merge_base_first: true,
        };
        let input = VerifyInput::new(
            &manifest(),
            &[crate::types::GateStage::Fast],
            vec![cmd_criterion()],
            vec![],
            true,
        );
        let works = vec![
            Work::Agent(Box::new(AgentWork {
                role: Role::Implement,
                profile: Profile::Standard,
                account: AccountId::scripted(),
                model: "m".into(),
                max_turns: 300,
                workspace: Some(workspace.clone()),
                brief: BriefInputs {
                    title: "t".into(),
                    ..BriefInputs::default()
                },
                network: Network::Open,
                env: env.clone(),
            })),
            Work::Command(Box::new(CommandWork {
                run: "x".into(),
                env: env.clone(),
                network: Network::None,
                inputs: vec![],
                outputs: vec!["o".into()],
                workspace: None,
            })),
            Work::Verify(Box::new(VerifyWork {
                workspace,
                env: env.clone(),
                input: input.clone(),
            })),
            Work::MergeCandidate(Box::new(MergeWork {
                branch: "t/APP-1".into(),
                onto: commit('b'),
                env,
                input,
            })),
        ];
        for work in works {
            let assignment = Assignment {
                attempt: AttemptId::new(1),
                step: StepId::new(2),
                run: RunId::new(3),
                ticket: Some(ticket()),
                project: project(),
                lease_expires: Time::from_millis(60_000),
                hard_deadline: Time::from_millis(3_600_000),
                no_progress_timeout: Span::from_minutes(10),
                weight: 2,
                work,
            };
            let json = serde_json::to_string(&assignment).unwrap();
            assert_eq!(
                serde_json::from_str::<Assignment>(&json).unwrap(),
                assignment
            );
        }
    }

    #[test]
    fn reports_round_trip() {
        let reports = vec![
            Report::Agent(Box::new(AgentReport {
                end: AgentEnd::UsageLimited {
                    resets: Some(Time::from_millis(5)),
                },
                result: Some(AgentOutput::Perform(crate::output::PerformOutput {
                    claim: crate::output::AgentClaim::Done,
                    summary: "s".into(),
                    plain_summary: "p".into(),
                    artifacts: vec!["a.md".into()],
                    questions: vec![],
                    discovered: vec![],
                })),
                invalid: vec!["why".into()],
                head: Some(Head {
                    sha: commit('c'),
                    tree: TreeHash::parse(&sha('d')).unwrap(),
                    patch_id: PatchId::parse(&sha('e')).unwrap(),
                    base: commit('a'),
                }),
                cost: Money::from_micros(1_500_000),
                tokens_in: 10,
                tokens_out: 20,
                inputs_opened: vec!["brief.md".into()],
                files: Vec::new(),
                usage: vec![],
            })),
            Report::Verify(VerifyFacts::default()),
            Report::MergeCandidate(MergeReport::Conflict),
            Report::MergeCandidate(MergeReport::Candidate {
                commit: commit('c'),
                tree: TreeHash::parse(&sha('d')).unwrap(),
                base: commit('a'),
                facts: Box::default(),
            }),
            Report::Command {
                exit_code: 2,
                outputs: vec![],
            },
            Report::Infra(EnvDetail::TimeoutInfra),
        ];
        for report in reports {
            let json = serde_json::to_string(&report).unwrap();
            assert_eq!(serde_json::from_str::<Report>(&json).unwrap(), report);
        }
        for end in [
            AgentEnd::Finished,
            AgentEnd::TimedOut { no_progress: true },
            AgentEnd::Crashed,
            AgentEnd::CredentialRejected,
        ] {
            assert_eq!(
                serde_json::from_str::<AgentEnd>(&serde_json::to_string(&end).unwrap()).unwrap(),
                end
            );
        }
    }

    #[test]
    fn the_definition_of_ready_is_checked_on_the_value() {
        let ok = NewTicket::change(project(), "t", vec![cmd_criterion()]);
        assert!(ok.problems().is_empty());
        let judgement_only = NewTicket::change(
            project(),
            "t",
            vec![Criterion::Judgement { text: "j".into() }],
        );
        assert_eq!(judgement_only.problems()[0].path, "criteria");
        let mut task = NewTicket::change(project(), "t", vec![]);
        task.kind = NewKind::Task {
            review: false,
            artifact: " ".into(),
        };
        assert_eq!(task.problems()[0].path, "artifact");
        let mut question = NewTicket::change(project(), "t", vec![]);
        question.kind = NewKind::Question {
            options: vec!["a".into()],
            recommended: 3,
            deadline: None,
            reversible: false,
            asked_by: None,
        };
        assert_eq!(question.problems().len(), 2);
        let mut untitled = ok;
        untitled.title = "  ".into();
        assert_eq!(untitled.problems()[0].path, "title");
    }

    #[test]
    fn a_long_incident_text_is_cut_to_what_the_state_accepts_and_stays_whole_letters() {
        use crate::apply::apply;
        use crate::state::State;
        use crate::time::Time;
        let long = "é".repeat(9_000);
        let new = NewIncident {
            kind: IncidentKind::Environment,
            fingerprint: long.clone(),
            summary: long.clone(),
            detail: long,
            subjects: Vec::new(),
            ticks: None,
        };
        let fitted = new.clone().fitted();
        assert!(fitted.fingerprint.len() <= INCIDENT_FINGERPRINT_MAX);
        assert!(fitted.summary.len() <= INCIDENT_TEXT_MAX);
        assert!(fitted.detail.len() <= INCIDENT_TEXT_MAX && fitted.detail.ends_with("..."));
        let mut state = State::new(crate::policy::Policy::default());
        let now = Time::from_millis(1);
        let refused = apply(&mut state, Command::RecordIncident(Box::new(new)), now);
        assert!(
            matches!(refused, Reply::Refused(_)),
            "the raw text is refused"
        );
        let kept = apply(&mut state, Command::RecordIncident(Box::new(fitted)), now);
        assert_eq!(kept, Reply::Done);
        assert_eq!(state.incidents().len(), 1);
        let short = NewIncident {
            kind: IncidentKind::Environment,
            fingerprint: "a".into(),
            summary: "b".into(),
            detail: "c".into(),
            subjects: Vec::new(),
            ticks: None,
        };
        assert_eq!(short.clone().fitted(), short);
    }
}
