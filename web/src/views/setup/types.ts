// The shapes the setup server (crates/setup/src/wizard.rs) answers with today, as the page reads them, plus the
// optional fields the new pages need (marked "proposed"; see "The setup server" in CONTRACT.md). A proposed field is
// optional here, so the pages work against the server as it is.

import type { AccountState, ProgramState, SignInState } from '../../api/types.ts';

export const STEP_IDS = ['folders', 'preflight', 'dependencies', 'instance', 'runtime', 'forge', 'runners', 'look', 'project', 'prove'] as const;
export type StepId = (typeof STEP_IDS)[number];

export type Verdict = 'pass' | 'info' | 'warn' | 'fail' | 'not_available';
export type StepStatus = 'pending' | 'done' | 'skipped' | 'failed';

export interface Check {
  id: string;
  title: string;
  verdict: Verdict;
  detail: string;
  fix: string;
}

export interface StepRecord {
  id: StepId;
  status: StepStatus;
  checks: Check[];
}

export type EngineState = 'running' | 'stopped' | 'missing' | 'restart_needed';

export type Action =
  | { type: 'enable_os_feature'; id: string; name: string; command: string[] }
  | { type: 'package_install'; id: string; name: string; command: string[] }
  | { type: 'download'; url: string; file_name: string; signer: string }
  | { type: 'run_installer'; id: string; name: string; file_name: string; args: string[] }
  | { type: 'start_engine'; name: string; wait_seconds: number }
  | { type: 'restart'; why: string };

export interface DepReport {
  engine_id: string;
  name: string;
  state: EngineState;
  version: string;
  plan: Action[];
  plan_text: string[];
  licence_url: string;
  licence_note: string;
  needs_terms: boolean;
}

export type OptionKind = 'runtime' | 'forge';

/** Why a key was not stored. Proposed; without it the server's own sentence is shown. */
type ProbeFailure = 'wrong_key' | 'no_model_access' | 'no_connection';

export type ProbeOutcome =
  | { result: 'proven'; identity: string; reach: string[]; note: string }
  | { result: 'unproven'; reason: string }
  | { result: 'rejected'; reason: string; why?: ProbeFailure }
  | { result: 'unreachable'; reason: string; why?: ProbeFailure };

export interface SecretMeta {
  name: string;
  kind: OptionKind;
  account: string;
  option: string;
  fingerprint: string;
  set_at: number;
  last_probe: ProbeOutcome;
  last_probe_at: number;
  revoke_hint: string;
  expiry: string;
}

export interface AuthOption {
  id: string;
  kind: OptionKind;
  adapter: string;
  provider: string;
  mode: string;
  label: string;
  summary: string;
  terms_note: string;
  field_label: string;
  how_to: string;
  revoke_hint: string;
  expiry: string;
  /** Proposed: the one the page marks as recommended. */
  recommended?: boolean;
  /** Proposed: where the vendor's terms are. */
  terms_link?: string;
  /** Proposed: the plain reason why this option cannot be used yet. */
  unavailable?: string;
  /** Proposed: the name of the program this option needs on this computer. */
  program?: string;
}

interface Note {
  kind: OptionKind;
  text: string;
}

interface AccountAnswers {
  id: string;
  option: string;
  accept_terms: boolean;
  secret: string;
}

export interface Answers {
  schema: number;
  folders: { install: string; projects: string; repositories: string[] };
  instance: { name: string; listen: string; start_at_login: boolean; parallel_steps: number };
  dependencies: { install_missing: boolean; accept_terms: boolean };
  runtime_account: AccountAnswers[];
  forge: AccountAnswers[];
  runner: { capacity: number };
  look: { theme: string; brand: string };
  project: { url: string };
}

export interface SetupRecord {
  schema: number;
  answers: Answers;
  steps: StepRecord[];
  dependency: DepReport | null;
  terms: { item: string; accepted_by: string; accepted_at: number }[];
  resume_pending: boolean;
}

/** Why a job ended badly, when the server can say. Proposed; the page also reads it from the message. */
export type JobErrorKind = 'elevation_refused' | 'restart_needed' | 'network' | 'other';

export interface JobView {
  running: boolean;
  what: string;
  error: string;
  log: string[];
  /** Proposed: a stable reason for the error. */
  error_kind?: JobErrorKind;
  /** Proposed: loading an image, or downloading, as it happens. */
  progress?: { label: string; done: number; total: number } | null;
}

export type OsName = 'windows' | 'macos' | 'linux' | (string & {});

export interface WizardView {
  version: string;
  os: OsName;
  sandbox: boolean;
  installed: boolean;
  default_install: string;
  default_projects: string;
  projects_dir: string;
  install_dir: string;
  instance_dir: string;
  report_path: string;
  state: SetupRecord;
  options: AuthOption[];
  notes: Note[];
  credentials: SecretMeta[];
  changes: string[];
  job: JobView;
  /**
   * Proposed: the vendor's program and its sign-in, in the shapes of the kernel's `GET /setup`, with the addresses
   * `/api/program/install`, `/api/signin`, `/api/signin/code` and `/api/signin/cancel`. Without it the page says that
   * signing in comes after setup.
   */
  ai?: {
    programs: ProgramState[];
    sign_ins: SignInState[];
    accounts: Pick<AccountState, 'id' | 'standing' | 'proposed' | 'models_checked'>[];
  };
  /** Proposed: what this release is. */
  release?: { version: string; engine_digest: string };
  /** Proposed: the first name of this computer's account, for the suggested name. */
  account_name?: string;
  /** Proposed: the page the person was on, so closing and opening again returns there. */
  current_page?: string;
}

interface Place {
  label: string;
  path: string;
}

export interface Listing {
  path: string;
  parent: string;
  folders: string[];
  more: boolean;
  places: Place[];
  note: string;
}

export interface CredentialRequest {
  kind: OptionKind;
  account: string;
  option: string;
  accept_terms: boolean;
  /** The secret. Sent once, never kept: the client does not store the request. */
  value: string;
}

export interface CredentialReply {
  stored: boolean;
  message: string;
  outcome: ProbeOutcome;
}
