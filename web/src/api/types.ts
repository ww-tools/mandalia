// The field-level contract between the interface and the kernel's API (api-contract.md, spec 11-app
// section 4, spec 03 section 10). The Rust API is built to these types; the mock kernel implements
// them. State is modelled as discriminated unions: a field exists only in the state that has it.
// Timestamps are ISO 8601 strings in UTC. Money is a number in the currency named beside it.
// Every list is a Page. Every response that concerns a ticket, run, step or attempt carries those ids.

export type Id = string;
export type Iso = string;
export type Cursor = string;

export interface Page<T> {
  items: T[];
  next: Cursor | null;
}

export interface ListQuery {
  after?: Cursor;
  limit?: number;
}

// ------------------------------------------------------------------ errors

export const ERROR_CODES = [
  'not_signed_in',
  'forbidden',
  'not_found',
  'conflict',
  'config_changed',
  'validation_failed',
  'bad_request',
  'kernel_unreachable',
  'kernel_not_ready',
  'server_error',
  'paused',
  'duplicate_request',
  'draft_failed',
  'folder_missing',
  'folder_not_allowed',
  'project_exists',
  'address_unreachable',
  'onboard_failed',
  /** A key or token the provider or code host turns down, is let do nothing with, or cannot be asked about. */
  'key_refused',
  'no_model_access',
  'no_connection',
  'code_not_copied',
  'not_available_yet',
  'busy',
  'setup_step_failed',
  'upgrade_refused',
  'backup_failed',
  'restore_failed',
  'module_failed',
  'unknown_error',
] as const;
export type ErrorCode = (typeof ERROR_CODES)[number];

export interface ApiErrorBody {
  /** A stable code; a code this interface does not know is shown as `unknown_error`. */
  code: string;
  /** One plain sentence. The interface shows its own words for a code, and this only as detail. */
  message: string;
}

export interface Problem {
  key: string;
  message: string;
}

/** 422 body: `validation_failed` with each problem against its key. */
export interface ValidationErrorBody extends ApiErrorBody {
  code: 'validation_failed';
  problems: Problem[];
}

// ------------------------------------------------------------------ shared small types

export type RoleId = 'intake' | 'onboard' | 'implement' | 'review' | 'diagnose' | 'perform';
/** The names a person sees, from `GET /roles`. */
export type RoleName = 'Planner' | 'Project setup' | 'Builder' | 'Reviewer' | 'Troubleshooter' | 'Task worker';

export type Effort = 'small' | 'standard' | 'large';

export interface Money {
  amount: number;
  currency: string;
  /** Set when a part of the cost is not known (an attempt ended before its cost was said): the figure reads "at least". */
  at_least?: boolean;
}

/** The actor of an activity line: one of the six workers by name, or the person, or mandalia itself. */
export type Actor = { kind: 'role'; role: RoleId; name: RoleName } | { kind: 'you' } | { kind: 'mandalia' };

// ------------------------------------------------------------------ status, banners, meter

export type UsageMeterUnit =
  | { kind: 'percent'; used_percent: number }
  | { kind: 'money'; spent: Money; limit: Money | null }
  | { kind: 'unknown' };

export interface UsageMeter {
  account: Id;
  label: string;
  unit: UsageMeterUnit;
  /** When the current allowance resets; null when the provider does not say. */
  resets_at: Iso | null;
}

export type Banner =
  | { kind: 'problem'; id: Id; summary: string; incident: Id }
  | { kind: 'config_undone'; id: Id; label: string; key: string }
  | { kind: 'restart_needed'; id: Id; keys: string[] }
  | { kind: 'upgrade_ready'; id: Id; version: string };

export interface Counts {
  /** Requests being written (the Building column). */
  building: number;
  checking: number;
  /** Asked and waiting for a worker. */
  waiting: number;
  ready_for_you: number;
  done_today: number;
  needs_you: number;
  workers_busy: number;
  workers_total: number;
}

export interface Status {
  instance: { name: string; version: string; engine_digest: string; settings_fingerprint: string };
  paused: boolean;
  /** `ask` publishes only after the person approves; `auto` publishes by itself. Same as `policy.merge`. */
  publishing: 'ask' | 'auto';
  counts: Counts;
  usage: UsageMeter[];
  /** Spent today against today's limit, for the status line. */
  spending_today: { spent: Money; limit: Money | null };
  banners: Banner[];
  now: Iso;
}

// ------------------------------------------------------------------ the event stream

export interface AuditEvent {
  type: 'audit';
  seq: number;
  /** Dotted kind such as `ticket.created` or `config.changed`. */
  kind: string;
  stream: string;
  at: Iso;
  summary: string;
}

export interface TickEvent {
  type: 'tick';
  seq: number;
  at: Iso;
}

export type StreamMessage = AuditEvent | TickEvent;

// ------------------------------------------------------------------ projects and onboarding

export type ProjectSource =
  | { kind: 'folder'; path: string }
  | { kind: 'address'; url: string }
  | { kind: 'starter'; starter: string }
  | { kind: 'host_repo'; repo: string };

export interface Project {
  id: Id;
  name: string;
  /** Ticket prefix, 2 to 5 capitals. */
  key: string;
  source: ProjectSource;
  /** The folder the project lives in on this computer. */
  folder: string;
  /** True when the folder is one the person already had; mandalia works on its own copy of it. */
  existing_folder: boolean;
  default_branch: string;
  onboarding: 'none' | 'proposed' | 'accepted';
  /** Whether anything checks changes to this project yet. */
  has_checks: boolean;
  /** What the project's settings file holds that was not understood. */
  warnings: string[];
  counts: { requests_open: number; needs_you: number };
}

export interface CreateProjectBody {
  source: ProjectSource;
  /** Optional display name; the kernel makes one from the folder or address when absent. */
  name?: string;
}

export interface FolderEntry {
  name: string;
  path: string;
}

/** `GET /folders?path=`: names only, never files, hidden folders left out (spec 10 section 1). */
export interface FolderListing {
  path: string;
  parent: string | null;
  roots: FolderEntry[];
  folders: FolderEntry[];
}

export type CheckResult =
  | { state: 'passes'; summary: string }
  | { state: 'fails'; summary: string }
  /** With a `command`, the check was proposed but could not be tried; `reason` says why in a plain sentence. */
  | { state: 'not_found'; reason?: string };

export interface OnboardCheck {
  id: Id;
  /** Three rows always exist (tests, lint, types); any further check is `other`. */
  kind: 'tests' | 'lint' | 'types' | 'other';
  /** What the check is, in plain words; shown for the `other` kind. */
  label: string;
  result: CheckResult;
  /** The exact command behind it; shown under Details only. */
  command: string | null;
}

export type OnboardProposal =
  | { state: 'reading'; project: Id }
  | { state: 'failed'; project: Id; error: ApiErrorBody }
  | {
      state: 'ready';
      project: Id;
      checks: OnboardCheck[];
      /** One sentence in plain words, or null when every kind of check was found. */
      note: string | null;
      /** True when no check could be found at all. */
      nothing_checks: boolean;
      /** The manifest as text (`[[gate]]`, `[brief]`), for Details and for changing the checks before saving. */
      manifest: string;
      /** The image the project names that is not on this computer, when that is so. */
      missing_image?: string;
    };

export interface Manifest {
  project: Id;
  text: string;
  version: number;
}

// ------------------------------------------------------------------ drafts (the intake role)

export interface DoneWhen {
  sentence: string;
  /** Under Details: the command or test behind the sentence. */
  detail: { kind: 'command' | 'test' | 'artifact' | 'judgement'; text: string };
}

export interface DraftRequest {
  order: number;
  title: string;
  summary: string;
  done_when: DoneWhen[];
  effort: Effort;
}

export interface ChoiceOption {
  id: string;
  label: string;
  /** What happens if this is chosen, in a sentence; absent when nothing is known about it. */
  effect?: string;
}

export interface DraftQuestion {
  id: Id;
  text: string;
  options: ChoiceOption[];
  recommended: string;
}

interface DraftBase {
  id: Id;
  project: Id;
  text: string;
  created_at: Iso;
}

export type Draft =
  | (DraftBase & { state: 'drafting' })
  /** `duplicate_of` names the open request that a dropped part repeats; `requests` holds what is left, maybe nothing. */
  | (DraftBase & { state: 'ready'; requests: DraftRequest[]; duplicate_of: { ticket: Id; title: string } | null })
  | (DraftBase & { state: 'question'; questions: DraftQuestion[] })
  | (DraftBase & { state: 'failed'; error: ApiErrorBody });

export interface CreateDraftBody {
  project: Id;
  text: string;
}
export interface ReviseDraftBody {
  text: string;
}
export interface StartDraftResponse {
  tickets: TicketSummary[];
  /** Open requests that parts of the draft turned out to repeat; nothing new was filed for them. */
  duplicates: TicketSummary[];
}

// ------------------------------------------------------------------ requests (tickets)

export type Stage = 'asked' | 'writing' | 'checking' | 'reviewing' | 'published' | 'needs_you' | 'stuck' | 'cancelled';
export type BoardColumn = 'asked' | 'building' | 'checking' | 'ready_for_you' | 'done_today';

export interface TicketSummary {
  id: Id;
  project: Id;
  project_name: string;
  kind: 'change' | 'task';
  title: string;
  stage: Stage;
  column: BoardColumn | null;
  effort: Effort;
  /** Who has it now. */
  who: Actor | null;
  /** When it entered this stage. */
  since: Iso;
  /** The second line of an entry, such as "Stuck after three tries". Null when there is nothing to add. */
  note: string | null;
  /** What it waits for from the person, if anything. */
  waiting_on_you: 'question' | 'todo' | 'approval' | 'stuck' | null;
  published_at: Iso | null;
}

export interface TimelineEntry {
  seq: number;
  at: Iso;
  actor: Actor;
  sentence: string;
  step: Id | null;
  attempt: Id | null;
}

export type AttemptState = 'running' | 'succeeded' | 'failed' | 'cancelled';

export interface AttemptSummary {
  id: Id;
  /** Null for work on a project that no request asked for. */
  ticket: Id | null;
  run: Id;
  step: Id;
  number: number;
  /** Null for a step no worker's role does, such as running the checks. */
  role: RoleName | null;
  state: AttemptState;
  /** Null until a worker has taken it. */
  started_at: Iso | null;
  ended_at: Iso | null;
  cost: Money;
  /** One sentence from the step's own progress. */
  summary: string;
}

export type CriterionState =
  | { state: 'not_run' }
  | { state: 'passed'; evidence: string | null }
  | { state: 'failed'; evidence: string | null }
  | { state: 'skipped'; reason: string };

export interface CriterionResult {
  id: Id;
  /** "Done when" as a sentence. */
  sentence: string;
  kind: 'command' | 'test' | 'artifact' | 'judgement';
  /** The command or selector; under Details only. */
  detail: string;
  result: CriterionState;
}

export type UndoState = { available: false; reason: string } | { available: true } | { available: false; filed: Id };

export interface TicketDetail extends TicketSummary {
  body: string;
  /** What the implementer returned, in plain words; shown first once finished. */
  plain_summary: string | null;
  /** The sentence for the current stage, taken from the step's progress events. */
  stage_sentence: string;
  timeline: TimelineEntry[];
  attempts: AttemptSummary[];
  cost: Money;
  merged_commit: string | null;
  criteria: CriterionResult[];
  /** An address of the running project service, when it has one. */
  try_it: { url: string } | null;
  undo: UndoState;
  /** Open needs-you items on this request. */
  needs_you: NeedsYouItem[];
  deps: Id[];
  run: Id | null;
}

export interface TicketQuery extends ListQuery {
  project?: Id;
  state?: Stage;
  needs_human?: boolean;
}

export interface CreateTicketBody {
  project: Id;
  title: string;
  body: string;
  effort: Effort;
  done_when?: string[];
}
export interface RestartTicketBody {
  change?: string;
}
export interface CancelTicketResponse {
  ticket: TicketSummary;
}
export interface UndoTicketResponse {
  /** The request that reverts the change. */
  ticket: TicketSummary;
}

// ------------------------------------------------------------------ needs you

export interface AnswerButton {
  action: 'answer';
  option: string;
  label: string;
  recommended: boolean;
  /** What happens if this is chosen. */
  effect: string;
}
export interface TodoButton {
  action: 'todo_done' | 'todo_skip';
  label: string;
  recommended: boolean;
}
export interface StuckButton {
  action: 'try_again' | 'change_request' | 'cancel';
  label: string;
  recommended: boolean;
}
export interface ApprovalButton {
  action: 'approve' | 'ask_for_changes' | 'show_change';
  label: string;
  recommended: boolean;
}

interface NeedsYouBase {
  id: Id;
  project: Id;
  project_name: string;
  ticket: Id | null;
  ticket_title: string | null;
  asked_at: Iso;
}

export type NeedsYouItem =
  | (NeedsYouBase & {
      kind: 'question';
      text: string;
      asker: Actor;
      buttons: AnswerButton[];
      /** "If you do nothing, <default> on <date>": null when the question has no deadline. */
      if_nothing: { option: string; label: string; on: Iso } | null;
    })
  | (NeedsYouBase & { kind: 'todo'; text: string; buttons: TodoButton[] })
  | (NeedsYouBase & {
      kind: 'stuck';
      /** Two or three sentences from the diagnosis: what was tried. */
      tried: string[];
      cause: string | null;
      buttons: StuckButton[];
    })
  | (NeedsYouBase & {
      kind: 'approval';
      /** The step that waits; the `decide` endpoint takes this id. */
      step: Id;
      summary: string;
      files_changed: number;
      buttons: ApprovalButton[];
    });

export interface AnswerQuestionBody {
  option: string;
}
export interface DecideApprovalBody {
  approved: boolean;
  /** Free text for "Ask for changes". */
  note?: string;
}

// ------------------------------------------------------------------ activity

export type ActivityDetail =
  | { kind: 'command'; command: string; output: string | null }
  | { kind: 'file'; path: string; change: string }
  | { kind: 'change'; summary: string; files: { path: string; added: number; removed: number }[] };

export interface ActivityLine {
  seq: number;
  at: Iso;
  /** Null for a line with no actor, such as "Faster tests on shop-api was published." */
  actor: Actor | null;
  /** The sentence without the actor's name; the view puts the name in front. */
  sentence: string;
  /** Null for a line about the whole of mandalia, such as a change of settings. */
  project: Id | null;
  project_name: string | null;
  ticket: Id | null;
  /** The exact command, file or change; null where there is none. */
  detail: ActivityDetail | null;
}

export interface ActivityQuery extends ListQuery {
  project?: Id;
  ticket?: Id;
}

// ------------------------------------------------------------------ runs (Advanced)

export type RunState = 'pending' | 'running' | 'waiting' | 'succeeded' | 'failed' | 'cancelled';
export type StepState = 'pending' | 'ready' | 'leased' | 'running' | 'succeeded' | 'failed' | 'skipped' | 'cancelled';

export interface StepSummary {
  id: Id;
  run: Id;
  ticket: Id | null;
  name: string;
  executor: string;
  state: StepState;
  needs: Id[];
  attempts: Id[];
}

export interface RunSummary {
  id: Id;
  project: Id;
  pipeline: string;
  ticket: Id | null;
  state: RunState;
  started_at: Iso | null;
  ended_at: Iso | null;
}

export interface RunDetail extends RunSummary {
  steps: StepSummary[];
}

export interface StartPipelineBody {
  inputs?: Record<string, string>;
}

export interface AttemptDetail extends AttemptSummary {
  step_name: string;
  workspace: string | null;
  exit: { code: number } | { signal: string } | null;
}

/** `GET /attempts/{id}/log?from=<byte>`: text, redacted. */
export interface AttemptLogChunk {
  attempt: Id;
  step: Id;
  run: Id;
  /** Null for work on a project that no request asked for. */
  ticket: Id | null;
  from: number;
  next: number;
  text: string;
  done: boolean;
}

// ------------------------------------------------------------------ services, schedules

export type ServiceState =
  | { state: 'running'; since: Iso }
  | { state: 'starting' }
  | { state: 'stopped' }
  | { state: 'failing'; restarts_last_hour: number; reason: string };

export interface ServiceInfo {
  id: Id;
  /** Null for a service of mandalia's own. */
  project: Id | null;
  name: string;
  enabled: boolean;
  /** Null for a service with no page to open. */
  route: string | null;
  port: number | null;
  status: ServiceState;
}

export interface ScheduleInfo {
  id: Id;
  project: Id;
  name: string;
  cron: string;
  /** The schedule in a sentence, such as "Every night at 3". */
  when: string;
  enabled: boolean;
  overlap: 'skip' | 'queue' | 'allow';
  catch_up: 'none' | 'one' | 'all';
  last_run: { at: Iso; state: RunState; run: Id } | null;
  next_at: Iso | null;
}

// ------------------------------------------------------------------ metrics, incidents, workers

export interface UsageWindow {
  account: Id;
  label: string;
  used_percent: number;
  resets_at: Iso | null;
  /** The level at which new agent steps are held. */
  hold_at_percent: number;
}

export interface MetricRow {
  /** 'all', a role, a role and the mark of its brief, or an effort. */
  key: string;
  attempts: number;
  /** Rates and costs are null while there is nothing to divide by. */
  work_failure_rate: number | null;
  first_pass_rate: number | null;
  attempts_per_request: number | null;
  cost_per_request: Money | null;
  /** A cost behind the figure is not known, so it reads "at least". */
  cost_at_least: boolean;
  /** Finished requests. */
  samples: number;
}

interface InputRow {
  role: string;
  name: string;
  given: number;
  opened: number;
  unused: boolean;
}

export interface Metrics {
  total: MetricRow;
  queue_age_seconds: number;
  flake_rate: number;
  self_work_share: number;
  usage_windows: UsageWindow[];
  by_role: MetricRow[];
  by_brief: MetricRow[];
  by_profile: MetricRow[];
  inputs: InputRow[];
}

export type IncidentState =
  | { state: 'open'; opened_at: Iso }
  | { state: 'cleared'; opened_at: Iso; cleared_at: Iso; by: 'you' | 'mandalia' };

export interface Incident {
  id: Id;
  project: Id | null;
  ticket: Id | null;
  /** One plain sentence. */
  summary: string;
  cause: string | null;
  /** The setting a problem came from, when it came from one. */
  key: string | null;
  status: IncidentState;
  replayable: boolean;
}

export interface IncidentReplay {
  incident: Id;
  steps: { at: Iso; sentence: string; detail: string | null }[];
}

export type WorkerState = 'idle' | 'busy' | 'offline';

export interface Worker {
  id: Id;
  name: string;
  builtin: boolean;
  labels: string[];
  capacity: number;
  used: number;
  state: WorkerState;
  last_seen: Iso;
}

export interface WorkerTokenResponse {
  /** Shown once and never again. */
  token: string;
  expires_at: Iso;
}

// ------------------------------------------------------------------ settings: schema, values, history

export const CONFIG_SECTIONS = [
  'general',
  'folders',
  'ai_provider',
  'agents',
  'code_host',
  'spending',
  'automation',
  'workers',
  'look',
  'modules',
  'backups',
  'advanced',
  'about',
] as const;
export type ConfigSectionId = (typeof CONFIG_SECTIONS)[number];

export type ConfigValue = string | number | boolean | string[] | null;

export type ConfigFieldType =
  | { kind: 'bool' }
  | { kind: 'int'; min: number; max: number; unit: string | null }
  | { kind: 'number'; min: number; max: number; unit: string | null }
  | { kind: 'text'; max_length: number; pattern: string | null }
  | { kind: 'choice'; choices: { id: string; label: string }[] }
  | { kind: 'list'; item: 'text' | 'choice'; choices: { id: string; label: string }[] | null }
  | { kind: 'time'; format: 'hh:mm' }
  | { kind: 'folder' }
  | { kind: 'secret_ref'; secret_kind: string };

export interface ConfigField {
  /** The dotted key, such as `limits.max_parallel`. */
  key: string;
  section: ConfigSectionId;
  /** Which file holds it. */
  file: 'config' | 'personal' | 'project';
  label: string;
  help: string;
  type: ConfigFieldType;
  default: ConfigValue;
  level: 'simple' | 'advanced';
  needs_restart: boolean;
  /** A dangerous setting asks once and says this. Null when it is not dangerous. */
  dangerous: { consequence: string } | null;
  /** A key that cannot be edited in the app, and why. Only `instance.data_dir` at the start. */
  file_only: { reason: string } | null;
  /** Always false for a credential field; those are write-only and handled by `/secrets`. */
  readable: boolean;
}

export interface ConfigSection {
  id: ConfigSectionId;
  label: string;
  help: string;
  level: 'simple' | 'advanced';
}

export interface ConfigSchema {
  schema_version: number;
  sections: ConfigSection[];
  fields: ConfigField[];
}

export interface ConfigValues {
  version: number;
  values: Record<string, ConfigValue>;
  /** Keys set by the environment, with the reason: shown with their value, locked. */
  locked: Record<string, string>;
  fingerprint: string;
}

export interface ConfigPatch {
  /** The version the app started from. */
  version: number;
  /** Only what changed. */
  changes: Record<string, ConfigValue>;
}

export interface ConfigPatchResponse extends ConfigValues {
  /** Keys that changed and need a restart to take effect. */
  restart_needed: string[];
}

export interface ConfigHistoryEntry {
  version: number;
  at: Iso;
  who: 'you' | 'mandalia';
  summary: string;
  changes: { key: string; label: string; from: ConfigValue; to: ConfigValue }[];
  /** True for the version now in use. */
  current: boolean;
}

// ------------------------------------------------------------------ personal (personal.toml)

export interface Personal {
  you: { name: string; greeting: boolean };
  look: {
    colours: string;
    light: 'system' | 'day' | 'lamplight';
    typefaces: 'averia' | 'alegreya' | 'clear' | 'round' | 'system';
    text_size: 'small' | 'regular' | 'large' | 'largest';
    rows: 'roomy' | 'compact';
    movement: 'system' | 'still';
    contrast: 'usual' | 'stronger';
    paper_grain: boolean;
  };
  notice: { when_needed: 'none' | 'notice' | 'sound' | 'both'; quiet_from: string; quiet_until: string };
  activity: { detail: 'plain' | 'with-commands' };
  home: { landing: 'all-projects' | 'last-project'; activity_shown: boolean; hidden_views: string[] };
  formats: {
    clock: 'system' | '12' | '24';
    week_starts: 'system' | 'monday' | 'sunday' | 'saturday';
    date: string;
    currency_sign: string;
  };
}

/** `PATCH /personal`: any subset, nested. */
export type PersonalPatch = { [K in keyof Personal]?: Partial<Personal[K]> };

// ------------------------------------------------------------------ secrets (write-only)

export interface SecretInfo {
  name: string;
  label: string;
  kind: string;
  /** Whether a value is stored. The value is never returned. */
  set: boolean;
  last_tested: { at: Iso; ok: boolean; message: string } | null;
  expires_at: Iso | null;
  revoke_hint: { page: string; menu_path: string } | null;
}

export interface SecretTestResult {
  name: string;
  ok: boolean;
  message: string;
  at: Iso;
}

// ------------------------------------------------------------------ setup, catalogue

export const SETUP_STEPS = ['runtime', 'forge', 'runners', 'project', 'prove'] as const;
export type SetupStepId = (typeof SETUP_STEPS)[number];

export type SetupStepState =
  | { state: 'todo' }
  | { state: 'running'; message: string }
  | { state: 'done'; summary: string }
  | { state: 'skipped' }
  | { state: 'failed'; error: ApiErrorBody };

export interface SetupStepInfo {
  id: SetupStepId;
  optional: boolean;
  status: SetupStepState;
}

export interface SetupState {
  /** True until the person has finished setup once; the window then opens on setup, not Home. */
  first_run: boolean;
  steps: SetupStepInfo[];
  /** The step the person should be on. */
  current: SetupStepId | null;
  /** The accounts and code host connected so far. */
  accounts: AccountState[];
  /** The programs an AI provider needs on this computer, one for each that an option names. */
  programs: ProgramState[];
  /** The sign-ins going on, or ended since mandalia last started: at most one for each account. */
  sign_ins: SignInState[];
  prove: ProveState;
}

type ModelRole = Effort | 'reviewer';

/** Whether an account can still be used. `ending` is within 14 days of its end. */
type AccountStanding = { state: 'ok' } | { state: 'refused'; reason: string } | { state: 'ending'; ends_at: Iso };

export interface AccountState {
  id: Id;
  option: Id;
  provider: string;
  mode: AuthMode;
  probe: ProbeResult | null;
  /** A model for each kind of work; null when none matched, so nothing is proposed. */
  proposed: Record<ModelRole, string> | null;
  /** False for a subscription: its models cannot be listed, so the proposal is not checked. */
  models_checked: boolean;
  standing: AccountStanding;
}

export type ProgramState = { name: string; version: string } & (
  | { state: 'not_installed'; size_bytes: number }
  | { state: 'installing'; size_bytes: number; done_bytes: number }
  | { state: 'installed'; size_bytes: number }
  | { state: 'failed'; size_bytes: number; reason: string }
  /** This release has no checksum for the program on this computer, so it cannot be installed. */
  | { state: 'unnamed' }
);

export type SignInState = { account: Id; option: Id } & (
  | { state: 'starting' }
  | { state: 'waiting'; link: string }
  | { state: 'checking' }
  | { state: 'done' }
  | { state: 'cancelled' }
  | { state: 'timed_out' }
  | { state: 'failed'; reason: string }
);

export type ProveState =
  | { state: 'not_started' }
  | { state: 'running'; message: string }
  | { state: 'passed'; summary: string }
  | { state: 'failed'; error: ApiErrorBody };

export type SetupStepBody =
  | { step: 'runtime'; action: 'add_account'; option: Id; fields: Record<string, string>; accept_terms: boolean }
  | { step: 'runtime'; action: 'install_program'; option: Id; accept_terms: boolean }
  /** `account` signs an account in again; without it mandalia names a new one. */
  | { step: 'runtime'; action: 'sign_in'; option: Id; accept_terms: boolean; account?: Id }
  | { step: 'runtime'; action: 'sign_in_code'; account: Id; code: string }
  | { step: 'runtime'; action: 'cancel_sign_in'; account: Id }
  | { step: 'runtime'; action: 'probe'; account: Id }
  | { step: 'runtime'; action: 'map_effort'; account: Id; mapping: Record<Effort | 'reviewer', string> }
  | { step: 'forge'; action: 'add_connection'; option: Id; fields: Record<string, string>; accept_terms: boolean }
  | { step: 'forge'; action: 'probe'; account: Id }
  | { step: 'runners'; action: 'confirm'; capacity: number }
  | { step: 'project'; action: 'add'; source: ProjectSource }
  | { step: 'prove'; action: 'start' | 'live_run' }
  | { step: SetupStepId; action: 'skip' };

export type AuthMode = 'api_key' | 'subscription' | 'cloud' | 'app' | 'token';

export type AuthLogin =
  | { kind: 'secret'; fields: { name: string; label: string }[] }
  | { kind: 'interactive_command'; argv: string[] }
  | { kind: 'browser_code'; start_url: string };

export interface ProbeResult {
  ok: boolean;
  identity: string | null;
  models: string[];
  /** What the usage meter will be able to read. */
  meter: 'window' | 'money' | 'unknown';
  /** What is missing, when a code host permission is. */
  missing: string[];
  message: string;
}

/** Spec 10 section 4, `AuthOption`: what an adapter declares and the app renders. */
export interface AuthOption {
  id: Id;
  adapter: string;
  /** The adapter's label for the provider. */
  provider: string;
  mode: AuthMode;
  recommended: boolean;
  /** Null when the option can be used; otherwise the plain reason why not yet. */
  not_yet: string | null;
  /** One line under the name. */
  summary: string;
  /** The vendor's terms, which the person reads and agrees to first: a paragraph, a page, or both. */
  terms_note: string | null;
  terms_link: string | null;
  /** The program this option needs on this computer. */
  program: { name: string; version: string; terms_link: string; size: number | null; blocked: string | null } | null;
  login: AuthLogin;
  probe: { description: string };
  revoke_hint: { page: string; menu_path: string };
  expiry: 'from_probe' | 'ask' | 'none';
}

export interface Catalogue {
  runtime: AuthOption[];
  forge: AuthOption[];
}

// ------------------------------------------------------------------ roles, themes, modules, backups, about, parity

export interface RoleInfo {
  id: RoleId;
  name: RoleName;
  does: string;
  effort: Effort | 'reviewer' | 'request';
  workspace: 'read_only' | 'read_write';
  network: 'none' | 'open';
  may: string[];
  account: Id | null;
  model: string | null;
  brief: string;
  doing: Omit<MetricRow, 'key' | 'samples'>;
  numbers: { brief_budget_bytes: number; max_turns: number; timeout_minutes: number };
}

export interface ThemeInfo {
  id: string;
  name: string;
  scheme: 'light' | 'dark';
  builtin: boolean;
  /** The colour set a built-in pack belongs to, e.g. `pink-and-cream`. */
  set: string | null;
  /** Null when the pack loaded; otherwise what failed, with the measured ratio. */
  failure: { message: string; ratio: number | null } | null;
}

export type ModuleUiSlot = 'nav' | 'dashboard.widget' | 'ticket.panel' | 'project.panel' | 'run.panel' | 'settings.section';

export interface ModuleInfo {
  id: string;
  name: string;
  version: string;
  enabled: boolean;
  state: 'running' | 'stopped' | 'failing' | 'ui_only';
  ui: { slot: ModuleUiSlot; label: string; element: string; entry: string }[];
  permissions: string[];
}

export type BackupInfo = {
  id: Id;
  at: Iso;
  size_bytes: number;
  kind: 'automatic' | 'manual';
  verified: boolean;
};

export interface BackupRestoreResponse {
  restart_needed: boolean;
}

export type UpgradeState =
  | { state: 'idle'; checked_at: Iso | null }
  | { state: 'checking' }
  | { state: 'available'; version: string; notes: string; needs_approval: boolean }
  | { state: 'applying'; version: string }
  | { state: 'refused'; reason: string };

export interface AboutInfo {
  version: string;
  engine_digest: string;
  settings_fingerprint: string;
  /** Read-only; the same on every installation of this version (A29). */
  flags: Record<string, boolean | string | number>;
  upgrade: UpgradeState;
  report_available: boolean;
  /** What the installation checks found, as `GET /doctor` gives them. */
  checks: DoctorCheck[];
  /** Kernel-side licences (the interface bundles its own: see about/licences.ts). */
  licences: { name: string; licence: string }[];
}

export interface UpgradeCheckBody {
  path: string;
}

export interface ParityRow {
  command: string;
  surface: 'cli' | 'api';
  /** The app control that does the same thing, or null for an automation-only command. */
  control: string | null;
  automation_only: string | null;
}
export interface ParityTable {
  rows: ParityRow[];
}

// ------------------------------------------------------------------ the route table of the client

/** `GET /tickets/{id}/diff` */
export interface DiffFile {
  path: string;
  added: number;
  removed: number;
  /** A unified diff of this file, redacted like a log. */
  patch: string;
  /** True when the patch is not the whole of it. */
  cut: boolean;
}
export interface TicketDiff {
  ticket: Id;
  /** The commit it was published as, or null while it is a branch. */
  commit: string | null;
  files: DiffFile[];
  /** Changed files that are not listed. */
  left_out: number;
}

/** `GET /runs/{id}/artifacts` */
export interface RunArtifact {
  step: Id;
  name: string;
  hash: string;
  size_bytes: number;
}
export interface RunArtifacts {
  run: Id;
  artifacts: RunArtifact[];
  /** Files that are not listed, or are no longer kept. */
  left_out: number;
}

/** `GET /heartbeat` */
export interface TickPhase {
  name: string;
  last_ms: number;
  state: 'ok' | 'slow' | 'failed';
  last_at: Iso;
}
export interface Heartbeat {
  last_tick_at: Iso | null;
  tick_seconds: number;
  phases: TickPhase[];
}

/** `GET /doctor` and `POST /doctor/{id}/repair` (the answer is the check after the repair). */
export interface DoctorCheck {
  id: Id;
  label: string;
  state: 'ok' | 'warn' | 'fail';
  message: string;
  /** Present when a repair exists; `effect` says in a sentence what it changes. */
  repair: { effect: string } | null;
}
export interface DoctorReport {
  checked_at: Iso;
  checks: DoctorCheck[];
}

/** `GET /code-host/repos`: the repositories of the connected code host. 409 `conflict` when none is connected. */
export interface HostRepo {
  /** The name to show, such as "owner/blog". */
  name: string;
  /** Short text from the code host, or null. */
  description: string | null;
}

/** `POST /restart` */
export interface RestartResponse {
  restarting: boolean;
}

/**
 * Every endpoint the interface uses: method, path pattern, request body and response.
 * `client.ts` and the mock kernel both read this table's types.
 */
export interface Endpoints {
  'GET /status': { res: Status };
  'GET /projects': { res: Page<Project> };
  'POST /projects': { body: CreateProjectBody; res: Project };
  'GET /projects/{id}': { res: Project };
  'DELETE /projects/{id}': { res: { removed: Id } };
  'GET /folders': { res: FolderListing };
  'POST /projects/{id}/onboard': { res: OnboardProposal };
  'GET /projects/{id}/onboard': { res: OnboardProposal };
  'POST /projects/{id}/onboard/accept': { res: TicketSummary };
  'GET /projects/{id}/manifest': { res: Manifest };
  'POST /projects/{id}/manifest': { body: { text: string; version: number }; res: TicketSummary };
  'POST /drafts': { body: CreateDraftBody; res: Draft };
  'GET /drafts/{id}': { res: Draft };
  'POST /drafts/{id}/start': { res: StartDraftResponse };
  'POST /drafts/{id}/revise': { body: ReviseDraftBody; res: Draft };
  'DELETE /drafts/{id}': { res: { removed: Id } };
  'GET /tickets': { res: Page<TicketSummary> };
  'POST /tickets': { body: CreateTicketBody; res: TicketSummary };
  'GET /tickets/{id}': { res: TicketDetail };
  'POST /tickets/{id}/cancel': { res: CancelTicketResponse };
  'POST /tickets/{id}/restart': { body: RestartTicketBody; res: TicketSummary };
  'POST /tickets/{id}/undo': { res: UndoTicketResponse };
  'GET /needs-you': { res: Page<NeedsYouItem> };
  'POST /questions/{id}/answer': { body: AnswerQuestionBody; res: { answered: Id } };
  'POST /approvals/{step}/decide': { body: DecideApprovalBody; res: { decided: Id } };
  'GET /runs': { res: Page<RunSummary> };
  'GET /runs/{id}': { res: RunDetail };
  'POST /projects/{id}/pipelines/{pipeline}/start': { body: StartPipelineBody; res: RunSummary };
  'GET /attempts/{id}': { res: AttemptDetail };
  'GET /attempts/{id}/log': { res: AttemptLogChunk };
  'GET /activity': { res: Page<ActivityLine> };
  'POST /pause': { res: Status };
  'POST /resume': { res: Status };
  'GET /services': { res: Page<ServiceInfo> };
  'POST /services/{id}/enable': { res: ServiceInfo };
  'POST /services/{id}/disable': { res: ServiceInfo };
  'GET /schedules': { res: Page<ScheduleInfo> };
  'POST /schedules/{id}/enable': { res: ScheduleInfo };
  'POST /schedules/{id}/disable': { res: ScheduleInfo };
  'POST /schedules/{id}/run': { res: RunSummary };
  'GET /metrics': { res: Metrics };
  'GET /incidents': { res: Page<Incident> };
  'POST /incidents/{id}/clear': { res: Incident };
  'GET /incidents/{id}/replay': { res: IncidentReplay };
  'GET /runners': { res: Page<Worker> };
  'POST /runners/tokens': { res: WorkerTokenResponse };
  'GET /config/schema': { res: ConfigSchema };
  'GET /config': { res: ConfigValues };
  'PATCH /config': { body: ConfigPatch; res: ConfigPatchResponse };
  'GET /config/history': { res: Page<ConfigHistoryEntry> };
  'POST /config/history/{version}/restore': { res: ConfigPatchResponse };
  'GET /personal': { res: Personal };
  'PATCH /personal': { body: PersonalPatch; res: Personal };
  'GET /secrets': { res: Page<SecretInfo> };
  'PUT /secrets/{name}': { body: string; res: SecretInfo };
  'POST /secrets/{name}/test': { res: SecretTestResult };
  'DELETE /secrets/{name}': { res: { removed: string } };
  'GET /setup': { res: SetupState };
  'POST /setup/{step}': { body: SetupStepBody; res: SetupState };
  'GET /catalogue': { res: Catalogue };
  'GET /roles': { res: Page<RoleInfo> };
  'GET /themes': { res: Page<ThemeInfo> };
  'GET /modules': { res: Page<ModuleInfo> };
  'POST /modules/{id}/enable': { res: ModuleInfo };
  'POST /modules/{id}/disable': { res: ModuleInfo };
  'GET /backups': { res: Page<BackupInfo> };
  'POST /backups': { res: BackupInfo };
  'POST /backups/{id}/restore': { res: BackupRestoreResponse };
  'GET /about': { res: AboutInfo };
  'POST /upgrade/check': { body: UpgradeCheckBody; res: UpgradeState };
  'POST /upgrade/approve': { res: UpgradeState };
  'GET /parity': { res: ParityTable };
  'GET /tickets/{id}/diff': { res: TicketDiff };
  'GET /runs/{id}/artifacts': { res: RunArtifacts };
  'GET /heartbeat': { res: Heartbeat };
  'GET /doctor': { res: DoctorReport };
  'POST /doctor/{id}/repair': { res: DoctorCheck };
  'GET /code-host/repos': { res: Page<HostRepo> };
  'POST /restart': { res: RestartResponse };
}

export type EndpointKey = keyof Endpoints;
