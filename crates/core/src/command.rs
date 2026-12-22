//! Everything that can happen to the state, as data: commands in, a reply out. Commands
//! are recorded for replay and assignments travel to runners as JSON, so all of it is serde.
//! The runner contract (assignments and reports) is defined here (spec 03 section 6).

use crate::manifest::{Env, Manifest, ManifestFound, Problem};
use crate::model::account::Reading;
use crate::model::attempt::{EnvDetail, Markers};
use crate::model::effect::EffectResult;
use crate::model::infra::{ExecMode, IncidentKind, ReplayRange};
use crate::model::ticket::Assignee;
use crate::names;
use crate::output::{AgentOutput, Criterion, Finding};
use crate::policy::Policy;
use crate::time::{Money, Span, Time};
use crate::types::{
    AccountId, AttemptId, BlobHash, CommitSha, DraftId, EffectId, ForgeId, GateStage, IncidentId,
    Network, PatchId, PipelineRef, Priority, Profile, ProjectId, ProjectKey, Role, RunId, RunnerId,
    ScheduleId, ServiceId, StepId, TicketId, TreeHash, sha256_hex,
};
use crate::verify_plan::{KnownGate, VerifyFacts, VerifyInput};
use serde::{Deserialize, Serialize};
use std::fmt;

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
    UnknownDraft,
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
        RefusalCode::UnknownDraft,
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
            RefusalCode::UnknownDraft => "unknown_draft",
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
    Drafted(DraftId),
    Imported {
        created: Vec<TicketId>,
        duplicates: Vec<TicketId>,
    },
    Assignments(Vec<Assignment>),
    /// Attempts the runner must stop and remove (the answer to a heartbeat).
    Cancellations(Vec<AttemptId>),
    /// A report that came after its attempt ended: refused like any late one, except that
    /// what it says was spent has been counted, so there is something to write.
    Late(Refusal),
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

    /// The change that makes the project's setup file hold `text`: the one way the setup is
    /// saved, by hand or from a proposal.
    pub fn save_manifest(project: ProjectId, text: &str) -> NewTicket {
        // The file ends with a line break, so that the text in the request can be copied exactly.
        let mut text = text.to_string();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        let digest = sha256_hex(text.as_bytes());
        let file = format!("{}/{}", names::MANIFEST_DIR, names::PROJECT_MANIFEST);
        let check = Criterion::Command {
            run: format!("echo '{digest}  {file}' | sha256sum -c -"),
            says: "The project setup file has the new text.".to_string(),
        };
        let title = format!("Save how the project is checked ({})", &digest[..8]);
        let mut new = NewTicket::change(project, &title, vec![check]);
        new.body = format!("Make `{file}` hold exactly the text below.\n\n```toml\n{text}```\n");
        new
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
    /// True when the runner can hand a step the credential of its account.
    #[serde(default)]
    pub holds_credentials: bool,
}

/// What a credential probe was about.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub enum ProbeSubject {
    Account(AccountId),
    Forge(ForgeId),
}

/// `account/<id>` or `forge/<id>`: the name of its audit stream, and its key when stored.
impl fmt::Display for ProbeSubject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProbeSubject::Account(id) => write!(f, "account/{id}"),
            ProbeSubject::Forge(id) => write!(f, "forge/{id}"),
        }
    }
}

impl From<ProbeSubject> for String {
    fn from(subject: ProbeSubject) -> String {
        subject.to_string()
    }
}

impl TryFrom<String> for ProbeSubject {
    type Error = String;

    fn try_from(text: String) -> Result<ProbeSubject, String> {
        let found = match text.split_once('/') {
            Some(("account", id)) => AccountId::parse(id).ok().map(ProbeSubject::Account),
            Some(("forge", id)) => ForgeId::parse(id).ok().map(ProbeSubject::Forge),
            Some(_) | None => None,
        };
        found.ok_or_else(|| "not the name of a sign-in".to_string())
    }
}

/// The three answers of a probe. `Unknown` says why no answer about the credential itself
/// came (not reachable, cannot be tested), in words of our own: never the other side's text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeOutcome {
    Passed,
    Rejected,
    Unknown(String),
}

/// A credential to record: what the store of secrets knows of it, never its value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewCredential {
    pub name: String,
    pub kind: String,
    pub subject: ProbeSubject,
    pub fingerprint: String,
    pub expires_at: Option<Time>,
    pub revoke_hint: String,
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
pub(crate) fn clipped(text: String, max: usize) -> String {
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
    /// Stops using a project. Refused while it has a request or a run that is not finished;
    /// its folder is never touched.
    RemoveProject {
        project: ProjectId,
    },
    SetManifest {
        project: ProjectId,
        manifest: Box<Manifest>,
    },
    /// The engine read the manifest file at a commit of `main`. Ignored when `main` has
    /// moved on since.
    ManifestRead {
        project: ProjectId,
        commit: CommitSha,
        found: ManifestFound,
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
    /// A run that only probes commands on the project's main branch; see [`ProbeWork`].
    StartProbe {
        project: ProjectId,
        env: Box<Env>,
        checks: Vec<String>,
    },
    /// A person typed what they want: a planner drafts requests from it.
    CreateDraft {
        project: ProjectId,
        text: String,
    },
    /// The person changed what they typed, or answered a question: draft again.
    ReviseDraft {
        draft: DraftId,
        text: String,
    },
    /// Files every request of a ready draft, or none.
    StartDraft {
        draft: DraftId,
    },
    DropDraft {
        draft: DraftId,
    },
    /// Read a project and propose how to check it.
    StartOnboard {
        project: ProjectId,
    },
    /// Files the change that saves the project setup: `text`, or the proposal as it is.
    AcceptOnboard {
        project: ProjectId,
        text: Option<String>,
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
    /// The engine saw that what an incident was about is over: it closes and stays in the
    /// history. Nothing happens when none is open with this fingerprint.
    EndIncident {
        fingerprint: String,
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
    /// A credential was stored (or replaced under the same name).
    CredentialSet(Box<NewCredential>),
    CredentialRemoved {
        name: String,
    },
    /// The person agreed to the terms whose text has this digest.
    AcceptTerms {
        option: String,
        digest: String,
    },
    /// Fetch and install the program a runtime needs, at the version this release declares.
    /// Refused until the terms with the digest `terms` were accepted for it.
    InstallProgram {
        name: String,
        version: String,
        terms: String,
    },
    /// What a probe answered, for the epoch it was asked for (`State::probe_epoch`).
    CredentialProbe {
        subject: ProbeSubject,
        epoch: u64,
        outcome: ProbeOutcome,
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
    /// The request's branch; `None` for a look at one commit of main, which has no branch.
    pub branch: Option<String>,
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

/// Everything a brief says, as typed values (spec 12 section 3). `agents::brief` renders it;
/// nothing is read back out of a sentence.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefInputs {
    pub project: Option<ProjectId>,
    pub request_id: Option<TicketId>,
    pub title: String,
    pub body: String,
    pub criteria: Vec<Criterion>,
    /// For a review: how each of `criteria` stands, in the same order.
    pub criteria_results: Vec<Stood>,
    pub base: Option<CommitSha>,
    pub head: Option<CommitSha>,
    pub previous_findings: Vec<Finding>,
    pub decided_by_tools: Vec<String>,
    /// The project's checks, fast ones first.
    pub checks: Vec<BriefCheck>,
    /// The project's named tasks.
    pub tasks: Vec<BriefTask>,
    /// The work failures of the request so far.
    pub failures: u32,
    /// What a task produces; `None` for a change.
    pub artifact: Option<String>,
    /// This step solves a conflict with main.
    pub conflict: bool,
    /// Why the last result of this step, or of the one it replaces, was refused.
    pub refused: Vec<String>,
    /// Every finished attempt at the request, for the troubleshooter.
    pub history: Vec<Tried>,
    /// What a person answered to the questions of this request.
    pub answers: Vec<Answered>,
    /// The draft being worked on; absent until drafts exist.
    pub draft: Option<DraftInput>,
    /// The project's open requests, for the planner.
    pub open_requests: Vec<OpenRequest>,
    /// The file of the project that holds its notes; the runner reads it at `base`.
    pub notes_file: Option<String>,
    /// The classes of finding seen in this project, each with the words of its first
    /// sighting, so that a reviewer uses the same name again.
    pub known_classes: Vec<String>,
    /// A project pipeline step's own instruction.
    pub step_brief: Option<String>,
    /// The artifacts the step declared as inputs, by name.
    pub inputs: Vec<OutputFile>,
}

/// How one "done means" line stands when a review starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stood {
    Passed,
    Failed(String),
    ForYouToJudge,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefCheck {
    pub id: String,
    pub stage: GateStage,
    pub run: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BriefTask {
    pub id: String,
    pub run: String,
}

/// One finished attempt, as the troubleshooter reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tried {
    pub step: String,
    pub profile: Option<Profile>,
    pub outcome: Option<crate::model::attempt::Outcome>,
    pub refused: Vec<String>,
    pub checks: Vec<CheckResult>,
    pub findings: Vec<Finding>,
    pub cost: Money,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    pub id: String,
    pub passed: bool,
    pub failing_tests: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    pub question: String,
    pub option: String,
    pub note: String,
}

/// What a person typed, and what came back the last time (empty the first time).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftInput {
    pub text: String,
    pub last_round: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenRequest {
    pub id: TicketId,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentWork {
    pub role: Role,
    pub profile: Profile,
    pub account: AccountId,
    pub model: String,
    pub max_turns: u32,
    /// The attempt's own cost cap: what is left of the ticket's ceiling (the whole ceiling
    /// of its profile when there is no ticket).
    pub cost_cap: Money,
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
    /// Stored results of the merge gates by the tree they are about: the runner learns the
    /// candidate's tree only when it builds it (L17).
    pub known_trees: Vec<(TreeHash, KnownGate)>,
}

/// The most commands one probe tries; the setup of the environment comes on top.
pub(crate) const PROBE_COMMANDS: usize = 20;
/// The most of one command's last lines that a probe's answer keeps, in bytes.
pub const PROBE_LINES: usize = 2000;

/// A probe: find out whether commands can run at all. Each runs once in a container of its
/// own on a fresh copy of the code at `at`: first the environment's `setup` commands, with
/// network, then `checks`, without.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeWork {
    pub at: CommitSha,
    pub env: Env,
    pub checks: Vec<String>,
    /// The longest one command may take.
    pub limit: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeAnswer {
    Passed,
    Failed {
        last_lines: String,
    },
    /// It never got as far as judging the code: the program or the image is not there, or
    /// it did not finish.
    CouldNotRun {
        reason: String,
    },
}

/// One command of a probe and how it went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeRow {
    pub run: String,
    /// One of the environment's `setup` commands.
    pub setup: bool,
    pub answer: ProbeAnswer,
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
    Probe(Box<ProbeWork>),
}

impl Work {
    /// True when the runner keeps a workspace on the ticket's branch for this work.
    pub(crate) fn has_workspace(&self) -> bool {
        match self {
            Work::Agent(w) => w.workspace.is_some(),
            Work::Command(w) => w.workspace.is_some(),
            Work::Verify(_) => true,
            // A probe looks at a commit in a folder of its own.
            Work::MergeCandidate(_) | Work::Probe(_) => false,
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
    UsageLimited {
        resets: Option<Time>,
    },
    TimedOut {
        no_progress: bool,
    },
    Crashed,
    CredentialRejected,
    /// The turn cap or the cost cap was reached before the work was done.
    OutOfRoom,
    /// The provider was overloaded or failed.
    ProviderFailed,
    /// The new work held a credential, so the worker kept none of it. `invalid` says where,
    /// naming the credential and never its value.
    LeakedSecret,
    /// The computer ended the step after the agent had started: stopped from outside, its
    /// connection or its delivery lost. Not the work's fault, and what was spent is still told.
    CutOff(EnvDetail),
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
    /// False when the program ended without saying its cost.
    pub cost_known: bool,
    pub inputs_opened: Vec<String>,
    /// The files the step found under `/in`.
    pub inputs_offered: Vec<String>,
    /// The project notes were too long and only their start was given.
    #[serde(default)]
    pub notes_cut: bool,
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
    /// One row for each command of a probe, `setup` first, in the order they were given.
    Probe(Vec<ProbeRow>),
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
            Command::RemoveProject { project: project() },
            Command::CreateDraft {
                project: project(),
                text: "t".into(),
            },
            Command::ReviseDraft {
                draft: DraftId::new(1),
                text: "t".into(),
            },
            Command::StartDraft {
                draft: DraftId::new(1),
            },
            Command::DropDraft {
                draft: DraftId::new(1),
            },
            Command::StartOnboard { project: project() },
            Command::AcceptOnboard {
                project: project(),
                text: None,
            },
            Command::SetManifest {
                project: project(),
                manifest: Box::new(manifest()),
            },
            Command::ManifestRead {
                project: project(),
                commit: CommitSha::zero(),
                found: ManifestFound::Missing,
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
            Command::StartProbe {
                project: project(),
                env: Box::new(manifest().env),
                checks: vec!["x".into()],
            },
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
            Command::EndIncident {
                fingerprint: "outage:local".into(),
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
                holds_credentials: false,
            }),
            Command::RunnerClaim {
                runner: RunnerId::parse("builtin").unwrap(),
            },
            Command::RunnerHeartbeat {
                runner: RunnerId::parse("builtin").unwrap(),
                progress: vec![(
                    AttemptId::new(1),
                    Markers {
                        tokens_in: 3,
                        tokens_out: 4,
                        cost: Money::from_micros(5),
                        cost_known: false,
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
            Command::CredentialSet(Box::new(NewCredential {
                name: "forge.local".to_string(),
                kind: "token".to_string(),
                subject: ProbeSubject::Forge(ForgeId::parse("local").unwrap()),
                fingerprint: "c0ffee".to_string(),
                expires_at: None,
                revoke_hint: String::new(),
            })),
            Command::CredentialRemoved {
                name: "forge.local".to_string(),
            },
            Command::InstallProgram {
                name: "acme".to_string(),
                version: "1.0.0".to_string(),
                terms: "c0ffee".to_string(),
            },
            Command::AcceptTerms {
                option: "acme.api_key".to_string(),
                digest: "c0ffee".to_string(),
            },
            Command::CredentialProbe {
                epoch: 0,
                outcome: ProbeOutcome::Passed,
                subject: ProbeSubject::Forge(ForgeId::parse("local").unwrap()),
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
            Reply::Drafted(DraftId::new(2)),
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
            branch: Some("t/APP-1".into()),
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
                cost_cap: Money::from_units(3),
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
                known_trees: Vec::new(),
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
                cost_known: true,
                inputs_opened: vec!["brief.md".into()],
                inputs_offered: vec!["brief.md".into()],
                notes_cut: false,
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
            AgentEnd::OutOfRoom,
            AgentEnd::ProviderFailed,
            AgentEnd::LeakedSecret,
            AgentEnd::CutOff(EnvDetail::EngineError),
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
