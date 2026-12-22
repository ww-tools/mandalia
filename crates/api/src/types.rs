//! The requests and answers of the interface, in the shapes the web interface reads
//! (`web/src/api/types.ts`). A field the kernel cannot fill yet is optional and left null.

use crate::shape::{Defs, Shape, answer, request};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::marker::PhantomData;

/// One page of a list.
#[derive(serde::Serialize, Clone, Debug)]
pub(crate) struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<String>,
}

impl<T: Shape> Shape for Page<T> {
    fn shape(defs: &mut Defs) -> Value {
        crate::shape::object(vec![
            ("items", false, <Vec<T>>::shape(defs)),
            ("next", true, <Option<String>>::shape(defs)),
        ])
    }
}

/// Stands for "nothing but `{}`".
pub(crate) struct Empty(PhantomData<()>);

impl Shape for Empty {
    fn shape(_: &mut Defs) -> Value {
        json!({ "type": "object", "additionalProperties": false })
    }
}

answer! {
    struct ErrorBody {
        code: String, message: String, problems: Option<Vec<Problem>>, ticket: Option<String>,
        run: Option<String>, step: Option<String>, attempt: Option<String>
    }
    struct Problem { key: String, message: String }

    struct Health { ok: bool }
    struct Grant { url: String }

    /// `at_least` is there, and true, when part of the cost was never said.
    struct Money {
        amount: f64, currency: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        at_least: Option<bool>
    }
    /// Who did something: kind `role` (with `role` and `name`), `you`, or the product itself.
    struct Actor { kind: String, role: Option<String>, name: Option<String> }

    struct Instance { name: String, version: String, engine_digest: String, settings_fingerprint: String }
    struct Counts {
        building: u64, checking: u64, waiting: u64, ready_for_you: u64, done_today: u64,
        needs_you: u64, workers_busy: u64, workers_total: u64
    }
    struct UsageUnit { kind: String, used_percent: Option<u32>, spent: Option<Money>, limit: Option<Money> }
    struct UsageMeter { account: String, label: String, unit: UsageUnit, resets_at: Option<String> }
    struct SpendingToday { spent: Money, limit: Option<Money> }
    struct Banner {
        kind: String, id: String,
        #[serde(skip_serializing_if = "Option::is_none")] summary: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] incident: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] label: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] key: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] keys: Option<Vec<String>>
    }
    struct Status {
        instance: Instance, paused: bool, publishing: String, counts: Counts,
        usage: Vec<UsageMeter>, spending_today: SpendingToday, banners: Vec<Banner>, now: String
    }

    struct ProjectSourceView { kind: String, path: Option<String>, url: Option<String> }
    struct ProjectCounts { requests_open: u64, needs_you: u64 }
    struct Project {
        id: String, name: String, key: String, source: ProjectSourceView, folder: String,
        existing_folder: bool, default_branch: String, onboarding: String, has_checks: bool,
        warnings: Vec<String>, counts: ProjectCounts
    }
    struct FolderEntry { name: String, path: String }
    struct FolderListing { path: String, parent: Option<String>, roots: Vec<FolderEntry>, folders: Vec<FolderEntry> }
    struct ManifestView { project: String, text: String, version: u64 }

    struct DiffFile { path: String, added: u64, removed: u64, patch: String, cut: bool }
    /// What a request changed; `left_out` counts the files that are not listed.
    struct TicketDiff { ticket: String, commit: Option<String>, files: Vec<DiffFile>, left_out: u64 }
    struct RunArtifact { step: String, name: String, hash: String, size_bytes: u64 }
    /// The files a run produced; `left_out` counts those that are not listed or are gone.
    struct RunArtifacts { run: String, artifacts: Vec<RunArtifact>, left_out: u64 }

    struct TicketSummary {
        id: String, project: String, project_name: String, kind: String, title: String,
        stage: String, column: Option<String>, effort: String, who: Option<Actor>, since: String,
        note: Option<String>, waiting_on_you: Option<String>, published_at: Option<String>
    }
    struct TimelineEntry {
        seq: u64, at: String, actor: Actor, sentence: String,
        step: Option<String>, attempt: Option<String>
    }
    struct AttemptSummary {
        id: String, ticket: Option<String>, run: String, step: String, number: u64,
        role: Option<String>, state: String, started_at: Option<String>,
        ended_at: Option<String>, cost: Money, summary: String
    }
    struct CriterionState { state: String, evidence: Option<String>, reason: Option<String> }
    struct CriterionResult { id: String, sentence: String, kind: String, detail: String, result: CriterionState }
    struct UndoState {
        available: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        filed: Option<String>
    }
    struct TryIt { url: String }
    struct TicketDetail {
        id: String, project: String, project_name: String, kind: String, title: String,
        stage: String, column: Option<String>, effort: String, who: Option<Actor>, since: String,
        note: Option<String>, waiting_on_you: Option<String>, published_at: Option<String>,
        body: String, plain_summary: Option<String>, stage_sentence: String,
        timeline: Vec<TimelineEntry>, attempts: Vec<AttemptSummary>, cost: Money,
        merged_commit: Option<String>, criteria: Vec<CriterionResult>, try_it: Option<TryIt>,
        undo: UndoState, needs_you: Vec<NeedsYouItem>, deps: Vec<String>, run: Option<String>
    }
    struct TicketOnly { ticket: TicketSummary }

    struct Button { action: String, label: String, recommended: bool, option: Option<String>, effect: Option<String> }
    struct IfNothing { option: String, label: String, on: String }
    /// One thing that waits for the person. `kind` is `question`, `todo`, `stuck` or `approval`.
    struct NeedsYouItem {
        kind: String, id: String, project: String, project_name: String, ticket: Option<String>,
        ticket_title: Option<String>, asked_at: String, text: Option<String>, asker: Option<Actor>,
        buttons: Vec<Button>, if_nothing: Option<IfNothing>, tried: Option<Vec<String>>,
        cause: Option<String>, run: Option<String>, step: Option<String>, summary: Option<String>, files_changed: Option<u64>
    }
    struct Answered { answered: String, ticket: Option<String> }
    struct Decided { decided: String, run: String, ticket: Option<String> }

    struct StepSummary {
        id: String, run: String, ticket: Option<String>, name: String, executor: String,
        state: String, needs: Vec<String>, attempts: Vec<String>
    }
    struct RunSummary {
        id: String, project: String, pipeline: String, ticket: Option<String>, state: String,
        started_at: Option<String>, ended_at: Option<String>
    }
    struct RunDetail {
        id: String, project: String, pipeline: String, ticket: Option<String>, state: String,
        started_at: Option<String>, ended_at: Option<String>, steps: Vec<StepSummary>
    }
    struct Exit { code: Option<i32>, signal: Option<String> }
    struct AttemptDetail {
        id: String, ticket: Option<String>, run: String, step: String, number: u64,
        role: Option<String>, state: String, started_at: Option<String>,
        ended_at: Option<String>, cost: Money, summary: String,
        step_name: String, workspace: Option<String>, exit: Option<Exit>
    }
    struct LogChunk { attempt: String, step: String, run: String, ticket: Option<String>, from: u64, next: u64, text: String, done: bool }

    struct FileChange { path: String, added: u64, removed: u64 }
    struct ActivityDetail {
        kind: String, command: Option<String>, output: Option<String>, path: Option<String>,
        change: Option<String>, summary: Option<String>, files: Option<Vec<FileChange>>
    }
    struct ActivityLine {
        seq: u64, at: String, actor: Option<Actor>, sentence: String, project: Option<String>,
        project_name: Option<String>, ticket: Option<String>, run: Option<String>,
        step: Option<String>, attempt: Option<String>, detail: Option<ActivityDetail>
    }

    struct ServiceStateView { state: String, since: Option<String>, restarts_last_hour: Option<u64>, reason: Option<String> }
    struct ServiceInfo {
        id: String, project: Option<String>, name: String, enabled: bool, route: Option<String>,
        port: Option<u16>, status: ServiceStateView
    }
    struct LastRun { at: String, state: String, run: String }
    struct ScheduleInfo {
        id: String, project: String, name: String, cron: String, when: String, enabled: bool,
        overlap: String, catch_up: String, last_run: Option<LastRun>, next_at: Option<String>
    }

    struct UsageWindow {
        account: String, label: String, used_percent: u32, resets_at: Option<String>,
        hold_at_percent: u32
    }
    /// Rates and costs are absent while there is nothing to divide by. `samples` counts finished
    /// requests; `cost_at_least` says that a cost behind the figure is not known.
    struct MetricRow {
        key: String, attempts: u64, work_failure_rate: Option<f64>, first_pass_rate: Option<f64>,
        attempts_per_request: Option<f64>, cost_per_request: Option<Money>, cost_at_least: bool,
        samples: u64
    }
    /// A file given to agents: how many tries had it and how many opened it.
    struct InputRow { role: String, name: String, given: u64, opened: u64, unused: bool }
    struct Metrics {
        total: MetricRow,
        queue_age_seconds: u64, flake_rate: f64, self_work_share: f64,
        usage_windows: Vec<UsageWindow>, by_role: Vec<MetricRow>, by_brief: Vec<MetricRow>,
        by_profile: Vec<MetricRow>, inputs: Vec<InputRow>
    }
    struct IncidentStatus { state: String, opened_at: String, cleared_at: Option<String>, by: Option<String> }
    struct Incident {
        id: String, project: Option<String>, ticket: Option<String>, summary: String,
        cause: Option<String>, key: Option<String>, status: IncidentStatus, replayable: bool
    }
    struct ReplayStep { at: String, sentence: String, detail: Option<String> }
    struct IncidentReplay { incident: String, ticket: Option<String>, steps: Vec<ReplayStep> }
    struct Worker {
        id: String, name: String, builtin: bool, labels: Vec<String>, capacity: u32, used: u32,
        state: String, last_seen: String
    }
    struct WorkerToken { token: String, expires_at: String }
    struct Doing {
        attempts: u64, work_failure_rate: Option<f64>, first_pass_rate: Option<f64>,
        attempts_per_request: Option<f64>, cost_per_request: Option<Money>, cost_at_least: bool
    }
    struct RoleNumbers { brief_budget_bytes: u64, max_turns: u32, timeout_minutes: u64 }
    struct RoleInfo {
        id: String, name: String, does: String, effort: String, workspace: String,
        network: String, may: Vec<String>, account: Option<String>, model: Option<String>,
        brief: String, doing: Doing, numbers: RoleNumbers
    }
    struct Upgrade { state: String, checked_at: Option<String> }
    struct Licence { name: String, licence: String }
    struct About {
        version: String, engine_digest: String, settings_fingerprint: String,
        flags: BTreeMap<String, Value>, upgrade: Upgrade, report_available: bool,
        licences: Vec<Licence>, checks: Vec<DoctorCheck>
    }
    struct ParityRow { command: String, surface: String, control: Option<String>, automation_only: Option<String> }
    struct ParityTable { rows: Vec<ParityRow> }

    // Drafts and project setup. A field is left out in the states that do not have it.
    struct CheckDetail { kind: String, text: String }
    struct DoneWhen { sentence: String, detail: CheckDetail }
    struct DraftRequestView {
        order: u64, title: String, summary: String, done_when: Vec<DoneWhen>, effort: String
    }
    struct ChoiceView {
        id: String, label: String,
        #[serde(skip_serializing_if = "Option::is_none")] effect: Option<String>
    }
    struct DraftQuestionView { id: String, text: String, options: Vec<ChoiceView>, recommended: String }
    struct RepeatedView { ticket: String, title: String }
    struct DraftView {
        id: String, project: String, text: String, created_at: String, state: String,
        #[serde(skip_serializing_if = "Option::is_none")] requests: Option<Vec<DraftRequestView>>,
        #[serde(skip_serializing_if = "Option::is_none")] duplicate_of: Option<Option<RepeatedView>>,
        #[serde(skip_serializing_if = "Option::is_none")] questions: Option<Vec<DraftQuestionView>>,
        #[serde(skip_serializing_if = "Option::is_none")] error: Option<ErrorBody>
    }
    /// `duplicates` are the open requests that parts of the draft turned out to repeat.
    struct StartDraftResponse { tickets: Vec<TicketSummary>, duplicates: Vec<TicketSummary> }
    struct CheckResultView {
        state: String,
        #[serde(skip_serializing_if = "Option::is_none")] summary: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] reason: Option<String>
    }
    struct OnboardCheckView {
        id: String, kind: String, label: String, result: CheckResultView, command: Option<String>
    }
    struct OnboardView {
        state: String, project: String,
        #[serde(skip_serializing_if = "Option::is_none")] error: Option<ErrorBody>,
        #[serde(skip_serializing_if = "Option::is_none")] checks: Option<Vec<OnboardCheckView>>,
        #[serde(skip_serializing_if = "Option::is_none")] note: Option<Option<String>>,
        #[serde(skip_serializing_if = "Option::is_none")] nothing_checks: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")] manifest: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] missing_image: Option<String>
    }

    // The runner protocol.
    struct Registered { runner: String }
    struct Assignments { assignments: Vec<Value> }
    struct WorkIds { attempt: String, step: Option<String>, run: Option<String>, ticket: Option<String> }
    struct HeartbeatAnswer { cancel: Vec<WorkIds>, unwanted: Vec<WorkIds> }
    struct LogStored { stored: u64, attempt: String, step: String, run: String, ticket: Option<String> }
    struct ReportAnswer {
        accepted: bool, code: Option<String>, attempt: String, step: Option<String>,
        run: Option<String>, ticket: Option<String>
    }
    struct Stored { hash: String, attempt: String, step: String, run: String, ticket: Option<String> }

    struct SectionInfo { id: String, label: String, help: String, level: String }
    struct Consequence { consequence: String }
    struct Reason { reason: String }
    struct FieldInfo {
        key: String, section: String, file: String, label: String, help: String, r#type: Value,
        default: Value, level: String, needs_restart: bool, dangerous: Option<Consequence>,
        file_only: Option<Reason>, readable: bool
    }
    struct SchemaView { schema_version: u64, sections: Vec<SectionInfo>, fields: Vec<FieldInfo> }
    struct ConfigValues {
        version: u64, values: Map<String, Value>, locked: BTreeMap<String, String>,
        fingerprint: String
    }
    struct ConfigSaved {
        version: u64, values: Map<String, Value>, locked: BTreeMap<String, String>,
        fingerprint: String, restart_needed: Vec<String>
    }
    struct HistoryChange { key: String, label: String, from: Value, to: Value }
    struct HistoryEntry {
        version: u64, at: String, who: String, summary: String, changes: Vec<HistoryChange>,
        current: bool
    }

    struct LastTest { at: String, ok: bool, message: String }
    struct RevokeHint { page: String, menu_path: String }
    struct SecretInfo {
        name: String, label: String, kind: String, set: bool, fingerprint: Option<String>,
        last_tested: Option<LastTest>, expires_at: Option<String>, revoke_hint: Option<RevokeHint>
    }
    struct SecretTestResult { name: String, ok: bool, message: String, at: String }
    struct Removed { removed: String }

    struct ProbeDescription { description: String }
    /// The program that has to be installed first; `blocked` says why it cannot be yet.
    struct ProgramView {
        name: String, version: String, terms_link: String, size: Option<u64>,
        blocked: Option<String>
    }
    /// One way to sign in, as an adapter declares it.
    struct AuthOption {
        id: String, adapter: String, provider: String, mode: String, summary: String,
        recommended: bool, not_yet: Option<String>, terms_note: Option<String>,
        terms_link: Option<String>, login: Value, probe: ProbeDescription,
        revoke_hint: RevokeHint, expiry: Value, program: Option<ProgramView>
    }
    struct Catalogue { runtime: Vec<AuthOption>, forge: Vec<AuthOption> }

    struct SetupStatus {
        state: String, message: Option<String>, summary: Option<String>, error: Option<ErrorBody>
    }
    struct SetupStep { id: String, optional: bool, status: SetupStatus }
    /// What the last test of an account found.
    #[derive(serde::Deserialize)]
    struct ProbeResult {
        ok: bool, identity: Option<String>, models: Vec<String>, meter: String,
        missing: Vec<String>, message: String
    }
    /// `ok`, `refused` with a reason, or `ending` with the time.
    struct AccountStanding {
        state: String,
        #[serde(skip_serializing_if = "Option::is_none")] reason: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] ends_at: Option<String>
    }
    struct AccountState {
        id: String, option: String, provider: String, mode: String, probe: Option<ProbeResult>,
        proposed: Option<BTreeMap<String, String>>, models_checked: bool,
        standing: AccountStanding
    }
    /// `not_installed`, `installing`, `installed`, `failed` or `unnamed`.
    struct ProgramState {
        name: String, version: String, state: String,
        #[serde(skip_serializing_if = "Option::is_none")] size_bytes: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")] done_bytes: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")] reason: Option<String>
    }
    /// `starting`, `waiting` with the link, `checking`, `done`, `cancelled`, `timed_out` or
    /// `failed` with a reason.
    struct SignInState {
        account: String, option: String, state: String,
        #[serde(skip_serializing_if = "Option::is_none")] link: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] reason: Option<String>
    }
    struct SetupState {
        first_run: bool, steps: Vec<SetupStep>, current: Option<String>,
        accounts: Vec<AccountState>, programs: Vec<ProgramState>, sign_ins: Vec<SignInState>,
        prove: SetupStatus
    }

    struct BackupView { id: String, at: String, size_bytes: u64, kind: String, verified: bool }
    struct BackupRestore { restart_needed: bool }
    struct Repair { effect: String }
    struct DoctorCheck {
        id: String, label: String, state: String, message: String, repair: Option<Repair>
    }
    struct DoctorReport { checked_at: String, checks: Vec<DoctorCheck> }
    /// One part of the regular check: `state` is `ok`, `slow` or `failed`.
    struct TickPhase { name: String, last_ms: u64, state: String, last_at: String }
    struct Heartbeat { last_tick_at: Option<String>, tick_seconds: u64, phases: Vec<TickPhase> }
}

request! {
    #[allow(dead_code)]
    struct SourceBody { kind: String, path: Option<String>, url: Option<String>, starter: Option<String>, repo: Option<String> }
    struct CreateProjectBody { source: SourceBody, name: Option<String> }
    struct ManifestBody { text: String, version: u64 }
    struct CreateDraftBody { project: String, text: String }
    struct ReviseDraftBody { text: String }
    struct CriterionBody {
        kind: String, run: Option<String>, selector: Option<String>, name: Option<String>,
        says: Option<String>
    }
    struct CreateTicketBody {
        project: String, title: String, body: String, effort: String,
        done_when: Option<Vec<String>>, kind: Option<String>, artifact: Option<String>,
        criteria: Option<Vec<CriterionBody>>
    }
    struct RestartBody { change: Option<String> }
    struct AnswerBody { option: String }
    struct ConfigPatchBody { version: u64, changes: BTreeMap<String, Value> }
    struct PersonalPatchBody {
        you: Option<Value>, look: Option<Value>, notice: Option<Value>,
        activity: Option<Value>, home: Option<Value>, formats: Option<Value>
    }
    /// The fields of every action of every step; each action says which it needs. `fields`
    /// and `code` are secrets: they are never logged or sent back.
    #[allow(dead_code)]
    struct SetupStepBody {
        action: String, step: Option<String>, option: Option<String>, account: Option<String>,
        accept_terms: Option<bool>, code: Option<String>,
        fields: Option<BTreeMap<String, String>>, mapping: Option<BTreeMap<String, String>>,
        capacity: Option<u32>, source: Option<SourceBody>
    }
    struct DecideBody { approved: bool, note: Option<String> }
    struct StartPipelineBody { inputs: Option<BTreeMap<String, String>> }

    struct RegisterBody { labels: Vec<String>, capacity: u32, modes: Vec<String>, version: String, holds_credentials: bool }
    struct ClaimBody { runner: String, wait_ms: Option<u64> }
    struct ReportFile { name: String, blob: String }
    struct ProgressBody {
        attempt: String, log_bytes: u64, workspace_changed: Option<i64>,
        tokens_in: u64, tokens_out: u64, cost_micros: i64, cost_known: bool
    }
    struct HeartbeatBody { runner: String, progress: Vec<ProgressBody>, running: Vec<String> }
    /// `report` is the domain's `Report` as JSON; a field it does not have is refused.
    struct ReportBody { runner: String, attempt: String, report: Value, files: Option<Vec<ReportFile>> }
}
