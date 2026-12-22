# Decisions and notes

The notes of the interface's contract: where the contract left something open or two things disagreed, what was chosen.
The kernel (Rust) has to match these or say so. Each item names where it lives. The field-level statement follows the notes.

## Added or changed in the shapes

1. **`Stage` includes `asked`.** A request that no worker has picked up yet is `asked` (column `asked`), before
   `writing`. Stages: `asked writing checking reviewing published needs_you stuck cancelled`. (`types.ts`, `Stage`)
2. **`SetupState.first_run: boolean`.** The window shows setup only the first time. `GET /setup` carries the flag; the
   interface redirects `/` to `/setup` when it is true and never otherwise. (`App.tsx`)
3. **Drafts have four states:** `drafting`, `ready`, `question`, `failed`. `ready` carries `requests` (in order) and
   `duplicate_of: { ticket, title } | null`; a duplicate has an empty `requests`. `question` carries `questions`, each
   with `options` (id, label, effect) and a `recommended` id. (`types.ts`, `Draft`)
4. **Roles** are named `Planner`, `Project setup`, `Builder`, `Reviewer`, `Troubleshooter`, `Task worker`, with ids
   `intake onboard implement review diagnose perform`. The interface shows the names; only Advanced shows the ids.
5. **`GET /folders?path=`** was added. It returns `{ path, parent, roots, folders }`, folders by name only (never
   files, hidden folders left out), so that the in-page folder chooser works the same on every system. An empty `path`
   returns the starting places. Errors: `folder_missing`, `folder_not_allowed`.
6. **`PUT /secrets/{name}` takes the raw value as `text/plain`**, not JSON, so it never passes through a JSON
   encoder or a log of bodies. The response is the secret's `SecretInfo` (never the value).
7. **`ERROR_CODES` lists 29 codes** (`types.ts`). A code the interface does not know is shown as `unknown_error` and its
   own message goes under "Details". Every code has three-part text in `src/words/errors.ts`; a test fails without it.
8. **Banners** (`Status.banners`) are: `restart_needed`, `config_undone`, `upgrade_ready`, `problem`. The
   "mandalia has not answered since" banner is not from the kernel: the interface draws it from the stream drop.
9. **Paging** is `?after=<cursor>&limit=<n>` with `{ items, next }`; a cursor is opaque to the interface. The mock
   uses the index of the next item. Default limit 100, at most 500.
10. **`PATCH /config`** takes `{ version, changes }` and answers 409 `config_changed` for a stale version, 422
    `validation_failed` with `problems: [{ key, message }]` for bad values, locked keys and file-only keys (the message
    says why). The answer carries `restart_needed` keys. `GET /config/schema` is the one schema: section, label, help,
    type, default, level, `needs_restart`, `dangerous` (a consequence sentence), `file_only` (a reason), `readable`.
11. **Setting keys** that the mock serves are in `src/api/mock/schema.ts`. `policy.merge` is `approval` or `auto` (the
    top bar's "Before anything is published, ask me first" reads and writes it; `auto` asks once and names what changes).
    `you.name` is plain text only and is never put in markup.
12. **Pausing** is `POST /pause` and `POST /resume`; both answer the new `Status`.
13. **Every state-changing request** carries `X-Window: 1` and an `Idempotency-Key`; the client adds both. The mock kernel
    answers 403 `forbidden` to a change without `X-Window`, as the real kernel will.
14. **The event stream** is `GET /stream` (server-sent events). Audit events are `data: {seq, kind, stream, at, summary}`
    with `id: <seq>`; ticks are `event: tick`. After a drop the client reconnects with `Last-Event-ID`; the kernel
    replays everything after it. Views refresh on audit kinds with a prefix (`useResource(..., { refreshOn: ['ticket.'] })`).
    The frame also re-reads `Status` on any event, and on a tick at most every 15 seconds.

## The look

15. **Hash router.** Routes are `#/path` so that the kernel serves one `index.html` and nothing else needs to know the
    paths. Query is `#/path?x=y`.
16. **The six view folders and one route list.** `app/routes.ts` is written once; a view agent changes only its own folder.
17. **Colour packs gained `[extra]`** (optional named colours, spec 05 section 3 extended). `themes/README.md` states the format.
    Status mapping from the drawn tokens: `status_warn = status_danger` (the needs-you words colour), `status_info`
    is the cool blue used for "Stuck", `status_ok` the leaf green, `line` the rule-2 grey, `focus` the brand line colour,
    `accent` and `accent_ink` the main button.
18. **Contrast scope.** `line` is checked against the ground and the panel only (see `themes/README.md`); fields therefore sit
    on the ground colour. All other pairs are listed there.
19. **Four drawn hover colours failed 4.5:1** and were darkened by the least step that passes (`need_hover` in gold-and-rose,
    linen-and-ink and sage-and-cream by lamplight; `btn_hover` in linen-and-ink by day). The owner may prefer to redraw them.
20. **A pack's `[type]` is overridden by the person's typeface choice** (`data-type` on `<html>`, `themes/base.css`);
    `data-type` is always set, so a pack's `family_ui` does not reach the page (the pack's `--ui-family-mono` does). The size choice is one base number (15, 16, 18, 20) as `data-size`.
21. **Personal choices are cached in `localStorage` (`mandalia.look`) for the look only**, so the first paint wears it before
    `GET /personal` answers. Nothing else, and never a credential, is stored in the browser.
22. **The small mark is A4** (cut paper) below 32 px; see `src/mark/README.md`.

## The mock and the seed

23. **The drawing's numbers.** The brief says seventeen requests; the drawing's columns add up to eighteen (Asked 6, Building 4,
    Checking 2, Ready for you 1, Done today 5), so the seed has eighteen. Three projects: `my-site`, `shop-api`, `docs`.
24. **Needs you** is seeded with one of each kind: an approval (SITE-26, "New header colours"), a question (SHOP-21, "Which
    currency should prices be shown in?"), a stuck request (DOCS-9, "Search index for the docs") and a to-do.
25. **The clock** is fixed at `2026-12-21T15:04:00Z`. Ids count from fixed numbers. Two kernels give the same answers.
26. **Mock sign-in.** There is no sign-in in the mock; `not_signed_in` is a scenario. A real kernel sets a cookie when the
    window is opened from the app, and the client sends `credentials: 'same-origin'`.
27. **The planner and project setup are played from fixtures**, chosen by the words: fewer than four words or "better",
    "nicer" and the like give a question; a long text or several "and"s give several ordered requests; most words shared with an
    open request give `duplicate_of`; a folder named like `docs` or `empty` has no checks; a folder named `broken-site` fails.

## Added since the first contract (all in `src/api/types.ts` and the mock kernel)

28. **Seven endpoints** joined the table after the Advanced, Projects and Settings views asked for them:
    - `GET /tickets/{id}/diff` answers `TicketDiff`: the files of a request's change with a redacted unified diff each; `commit` is null while the change is still a branch; no change answers `files: []`.
    - `GET /runs/{id}/artifacts` answers `RunArtifacts`; `hash` is the blob hash that a blob route serves.
    - `GET /heartbeat` answers `Heartbeat`: the last tick and each named phase of a tick, `slow` meaning over its own budget.
    - `GET /doctor` answers `DoctorReport`; `POST /doctor/{id}/repair` answers the `DoctorCheck` after the repair (`server_error` if the repair did not finish). A check has `repair` only where `doctor --fix` can repair it.
    - `GET /code-host/repos` answers `Page<HostRepo>` (`name` such as `owner/blog`, the same string `ProjectSource { kind: 'host_repo', repo }` takes); 409 `conflict` when no code host is connected. The interface decides "connected" from `GET /setup` (the `forge` step is `done`).
    - `POST /restart` answers `{ restarting: true }`: the kernel drains running steps and restarts as it does for an upgrade. The restart banner, the Settings restart row and Backups use it.
29. **Starters** for an empty project are the ids `website`, `documentation`, `notes`, sent in `ProjectSource { kind: 'starter' }`. Their words are in `words/projects.ts`.
30. **The project's saved setup text** (`GET/POST /projects/{id}/manifest`). The project Settings page reads and writes only these parts and keeps every other line, comment and table as it was:
    ```toml
    [[checks]]
    name = "Tests"
    command = "npm test"
    enabled = false        # optional, default true

    [agents]
    notes = "text for the workers"
    ```
    `views/projects/manifest.ts` is the one place that knows this.
31. **A request's change** has no endpoint of its own: the interface reads the newest Activity line of kind `change` (`GET /activity?ticket=<id>`, its `detail.files`). The kernel must put such a line on the stream when the change is built. `GET /tickets/{id}/diff` is the Advanced view of the same thing.
32. **Event kinds.** The views read again when an audit event's kind starts with a prefix listed under "The event stream" below (that list is read from the source). The kernel's audit kinds must start with the prefix of what they concern.
33. **Lists are read whole** where a view needs the whole (Home reads up to 10 pages of 200 of `GET /tickets` and `GET /needs-you`; Advanced reads one page of 500); Activity reads 50 at a time with a "Show earlier activity" button. A board expected to hold far more than 2000 requests needs `GET /tickets?column=` with a count.
34. **Answering the Planner's question** is `POST /drafts/{id}/revise` with the original words plus the question and the chosen option's label.
35. **Ordering.** Needs you is shown oldest first; items on a request page too. The seeded to-do is therefore the first in full, not the approval the drawing shows.
36. **`useFormat().since`** counts from the browser clock unless given the kernel's `Status.now`; Home passes it.

## The setup server (a second API)

The setup pages talk to the setup server of `crates/setup` (`/api/state`, `/api/answers`, ...), not to the kernel. Its shapes are the second listing
below (`src/views/setup/types.ts`). The interface already reads these fields when the server sends them, and works without them:
`answers.look` carrying name, colour set, light, typeface and text size (today only `theme` and `brand`); `release { version, engine_digest }`;
`account_name`; `current_page`; `POST /api/check` with unsaved answers; `POST /api/restart`; `job.error_kind` (one of `elevation_refused`,
`restart_needed`, `network`, `other`; without it the page reads the message text); `job.progress { label, done, total }`; `AuthOption.recommended`.
Server texts (check titles, `plan_text`, error messages) are shown as they come, so they must pass the same reading-level and banned-word lint as the page (A21), or arrive as keys.
Until the look is saved by the server, setup applies the person's choices in the browser only.

## The AI connection (design of M6, sections 6.5a, 6.5b and 7)

44. **`POST /setup/runtime`** takes `add_account { option, fields, accept_terms }`, `install_program { option, accept_terms }`,
    `sign_in { option, accept_terms, account? }`, `sign_in_code { account, code }` and `cancel_sign_in { account }`; each answers
    the new `SetupState`. A key that is not stored is 422 `key_refused` or
    `no_model_access`, or 503 `no_connection`. `PUT /secrets/{name}` answers the same three. A program is installed only
    with `accept_terms` true.
45. **`GET /setup`** carries `programs` and `sign_ins`, and each account its `option`, `proposed`, `models_checked` and `standing`.
    The page reads it again every second while a program is installing or a sign-in is starting, waiting or checking.
46. **`GET /catalogue`** gives each option `summary`, `recommended`, `not_yet`, `terms_note`, `terms_link` and `program`
    (`{ name, version, terms_link, size, blocked }`). What is always on, such as practice mode, is not listed.

## UI extensions (spec 05 section 2)

37. **The entry of a module's UI** is read against `/modules/{id}/` on the kernel's origin: `entry: "ui/page.js"` is `/modules/<id>/ui/page.js`, which the kernel serves as `text/javascript`. An entry on another origin is refused and never imported.
38. **A module's own routes** are `/api/v1/modules/{id}/routes/<path>` (`host.module.fetch`); the kernel proxies them to the module. **The kernel's API** for a module is `/api/v1/<path>` (`host.api.fetch`) under the page's session; the kernel limits what a module may do by the `permissions` it declared. Both add `X-Window: 1`, and an `Idempotency-Key` on a change.
39. **Where each slot appears:** `nav` is a button in the top bar and a full page at `#/modules/<id>`; `dashboard.widget` under the board on Home; `ticket.panel` (`ticket-id`) on the Advanced request page; `run.panel` (`run-id`) on the Advanced run page; `project.panel` (`project-id`) on the project page; `settings.section` as a part of Settings (`#/settings/module-<id>`).
40. **Failure.** A module that cannot be loaded, does not define its element, throws while its element is placed, or reports an uncaught error from its own file is replaced by a card that names it, with Try again. The rest of the page is untouched.
41. **Types for module authors** are generated from `src/extensions/host-context.ts` into `extension-types/mandalia-extension.d.ts` (`npm run gen`; `gen:check` fails when it is stale).

## The window

42. **The smallest window is 800 by 600 CSS pixels.** The native window sets this as its minimum. Every main view and every setup page is tested there (WebKit and Chromium) at each of the four word sizes and each of the five typeface pairs: nothing clipped, nothing drawn over anything else, no control under 44 px, no sideways scrolling.
43. **Test hooks that are not contract.** `scripts/serve-mock.mjs` serves the built bundle, the mock kernel and the mock setup server for the browser tests, with two addresses that exist only there: `/__reset?scenario=<name>` (a fresh kernel) and `/__play` (what a worker would do: the newest asked request is built, checked and waits for the person's yes).

## What happened to each request from the views

Applied: the seven endpoints (28), `POST /restart` and the frame's Restart button, `GET /code-host/repos`, the shared `Choice` element ids (now from `useId`), the open/close state of an Activity line (`aria-expanded`), a failed save of a personal choice (now returned to the caller and shown with Try again).
Refused, with the reason:
- A separate endpoint for answering the Planner's question: `revise` already carries it (34).
- `useFormat().sinceKernel`: the views pass `Status.now` (36).
- A starters list endpoint: three fixed ids are enough until a fourth exists (29).
- A structured manifest next to the text: the text is the one source and the page keeps its other lines (30).
- Editing services and schedules from the project page, and an `?project=` filter on them: Advanced does it; the project page lists them.
- `GET /tickets/{id}/change`: the Activity line and the diff endpoint cover it (31).
- A restart endpoint for one service, and `outcome` on an attempt, `evidence_blob` on a criterion: nothing in the interface needs them yet; the page says what the contract carries.
- `DELETE /accounts/{id}`, a proposed model per effort on `ProbeResult`, `AboutInfo.signed`, `PATCH /projects/{id} { folder }` (re-point a moved folder), a served setup report, `dangerous.when` in the schema: each would need a view to use it; the Settings page today offers the nearest thing (remove the credential, a guess at the model, "Not signed" when the flag is not true, "Stop using", nothing, a danger that depends on the default).
- Setup server items (above): they are the setup server's to add; the interface already reads them when present.

## Asking for work and setting up a project (M6)

- `Money.at_least: true` marks a figure with a part that is not known; the interface writes "at least" before it.
- A draft with `duplicate_of` set may still carry `requests` (the parts that are not already on the board).
- `OnboardProposal.ready.manifest` is the text that would be saved, in the kernel's format (`[[gate]]` with `id`, `stage`, `run`; `[brief] notes`, a path).
  Changing the proposed checks does not use `accept`: the interface saves the changed text with `POST /projects/{id}/manifest`, with the version
  that `GET /projects/{id}/manifest` answers for a project that has none yet.
- `GET /blobs/{hash}` gives a run artifact's bytes; the interface shows them as text only.

## What the pages use before the kernel has it

`src/api/contract.test.ts` compares these types and the mock kernel with `crates/api/golden/openapi.json`. Its only
exceptions are listed there with the milestone that brings each: the code host (M7), themes, modules and a starter
(M9), upgrades (M10) and restart (M11). Two answers of the mock stay ahead of the kernel inside routes it has, so
that those pages can be tried: connecting a code host and the test run of setup, which the kernel answers with
`not_available_yet`.

## Every endpoint

Base address `/api/v1`. Every call sends the session cookie (same origin). A call that changes something also sends `X-Window: 1`
and an `Idempotency-Key`. An error is `{ code, message }` (`problems` for `validation_failed`) with the code in `ERROR_CODES`.
Lists are `Page<T>` (`?after=&limit=`). `GET /stream` is the event stream (server-sent events, below). `GET /modules/{id}/<entry>` serves
a module's UI files (note 37). The body of `PUT /secrets/{name}` is the raw value as `text/plain`.

| Endpoint | Body | Answer |
|---|---|---|
| `GET /status` |  | `Status` |
| `GET /projects` |  | `Page<Project>` |
| `POST /projects` | `CreateProjectBody` | `Project` |
| `GET /projects/{id}` |  | `Project` |
| `GET /folders` |  | `FolderListing` |
| `POST /projects/{id}/onboard` |  | `OnboardProposal` |
| `GET /projects/{id}/onboard` |  | `OnboardProposal` |
| `POST /projects/{id}/onboard/accept` |  | `TicketSummary` |
| `GET /projects/{id}/manifest` |  | `Manifest` |
| `POST /drafts` | `CreateDraftBody` | `Draft` |
| `GET /drafts/{id}` |  | `Draft` |
| `POST /drafts/{id}/start` |  | `StartDraftResponse` |
| `POST /drafts/{id}/revise` | `ReviseDraftBody` | `Draft` |
| `GET /tickets` |  | `Page<TicketSummary>` |
| `POST /tickets` | `CreateTicketBody` | `TicketSummary` |
| `GET /tickets/{id}` |  | `TicketDetail` |
| `POST /tickets/{id}/cancel` |  | `CancelTicketResponse` |
| `POST /tickets/{id}/restart` | `RestartTicketBody` | `TicketSummary` |
| `POST /tickets/{id}/undo` |  | `UndoTicketResponse` |
| `GET /needs-you` |  | `Page<NeedsYouItem>` |
| `GET /runs` |  | `Page<RunSummary>` |
| `GET /runs/{id}` |  | `RunDetail` |
| `POST /projects/{id}/pipelines/{pipeline}/start` | `StartPipelineBody` | `RunSummary` |
| `GET /attempts/{id}` |  | `AttemptDetail` |
| `GET /attempts/{id}/log` |  | `AttemptLogChunk` |
| `GET /activity` |  | `Page<ActivityLine>` |
| `POST /pause` |  | `Status` |
| `POST /resume` |  | `Status` |
| `GET /services` |  | `Page<ServiceInfo>` |
| `POST /services/{id}/enable` |  | `ServiceInfo` |
| `POST /services/{id}/disable` |  | `ServiceInfo` |
| `GET /schedules` |  | `Page<ScheduleInfo>` |
| `POST /schedules/{id}/enable` |  | `ScheduleInfo` |
| `POST /schedules/{id}/disable` |  | `ScheduleInfo` |
| `POST /schedules/{id}/run` |  | `RunSummary` |
| `GET /metrics` |  | `Metrics` |
| `GET /incidents` |  | `Page<Incident>` |
| `POST /incidents/{id}/clear` |  | `Incident` |
| `GET /incidents/{id}/replay` |  | `IncidentReplay` |
| `GET /runners` |  | `Page<Worker>` |
| `POST /runners/tokens` |  | `WorkerTokenResponse` |
| `GET /config/schema` |  | `ConfigSchema` |
| `GET /config` |  | `ConfigValues` |
| `PATCH /config` | `ConfigPatch` | `ConfigPatchResponse` |
| `GET /config/history` |  | `Page<ConfigHistoryEntry>` |
| `POST /config/history/{version}/restore` |  | `ConfigPatchResponse` |
| `GET /personal` |  | `Personal` |
| `PATCH /personal` | `PersonalPatch` | `Personal` |
| `GET /secrets` |  | `Page<SecretInfo>` |
| `PUT /secrets/{name}` | `string` | `SecretInfo` |
| `POST /secrets/{name}/test` |  | `SecretTestResult` |
| `GET /setup` |  | `SetupState` |
| `POST /setup/{step}` | `SetupStepBody` | `SetupState` |
| `GET /catalogue` |  | `Catalogue` |
| `GET /roles` |  | `Page<RoleInfo>` |
| `GET /themes` |  | `Page<ThemeInfo>` |
| `GET /modules` |  | `Page<ModuleInfo>` |
| `POST /modules/{id}/enable` |  | `ModuleInfo` |
| `POST /modules/{id}/disable` |  | `ModuleInfo` |
| `GET /backups` |  | `Page<BackupInfo>` |
| `POST /backups` |  | `BackupInfo` |
| `POST /backups/{id}/restore` |  | `BackupRestoreResponse` |
| `GET /about` |  | `AboutInfo` |
| `POST /upgrade/check` | `UpgradeCheckBody` | `UpgradeState` |
| `POST /upgrade/approve` |  | `UpgradeState` |
| `GET /parity` |  | `ParityTable` |
| `GET /tickets/{id}/diff` |  | `TicketDiff` |
| `GET /runs/{id}/artifacts` |  | `RunArtifacts` |
| `GET /heartbeat` |  | `Heartbeat` |
| `GET /doctor` |  | `DoctorReport` |
| `POST /doctor/{id}/repair` |  | `DoctorCheck` |
| `GET /code-host/repos` |  | `Page<HostRepo>` |
| `POST /restart` |  | `RestartResponse` |

## The event stream

`GET /stream` sends audit events as `data: {type: "audit", seq, kind, stream, at, summary}` with `id: <seq>`, and ticks as `event: tick`.
After a drop the client reconnects with `Last-Event-ID` and the kernel replays everything after it. The views read again when the
kind of an event starts with one of these prefixes (found in the source): `approval.`, `attempt.`, `backup.`, `budget.`, `config.`, `draft.`, `incident.`, `module.`, `project.`, `question.`, `run.`, `runner.`, `schedule.`, `secret.`, `service.`, `setup.`, `step.`, `ticket.`, `upgrade.`, `worker.`.

## Controls

`src/app/controls.ts` lists every control that changes something with the call it makes; `GET /parity` rows name them as `control`.
A test keeps the list equal to the calls the source makes (spec 11-app U1).

## Field-level types of the kernel API

This is `src/api/types.ts`, word for word. The interface and the mock kernel are written against it.

```ts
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
```

## Field-level types of the setup server

This is `src/views/setup/types.ts`, word for word. Fields marked optional are proposals; the interface works without them.

```ts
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
```

## The host context of extensions

This is `src/extensions/host-context.ts`, word for word (it is also published as `extension-types/mandalia-extension.d.ts`).

```ts
// The host context every extension element receives as its `host` property (spec 05 section 2). This file has no
// imports on purpose: `npm run gen` copies it, word for word, into the published types file for module authors
// (`web/extension-types/mandalia-extension.d.ts`).

export interface MandaliaEvent {
  seq: number;
  /** Dotted kind such as `ticket.created` or `config.changed`. */
  kind: string;
  stream: string;
  /** ISO 8601 time. */
  at: string;
  summary: string;
}

export interface HostContext {
  apiVersion: '1';
  /** The kernel's API. The path starts with `/`, for example `/tickets`. Answers with the module's own token. */
  api: { fetch(path: string, init?: RequestInit): Promise<Response> };
  /** This module's own routes, served by the module. The path starts with `/`. */
  module: { fetch(path: string, init?: RequestInit): Promise<Response> };
  /** Calls `handler` for each event whose kind starts with one of `kinds`. Returns a function that stops it. */
  events: { subscribe(kinds: string[], handler: (e: MandaliaEvent) => void): () => void };
  /** Opens a page of the application, for example `/projects` or `/requests/SITE-26`. */
  navigate(path: string): void;
  /** The colour pack the page wears now. Style with its custom properties (`--ui-...`), never literal colours. */
  theme: { id: string; onChange(handler: (id: string) => void): () => void };
}

/** What an extension element looks like to the host: any HTMLElement that accepts the context. */
export interface MandaliaExtensionElement extends HTMLElement {
  host?: HostContext;
}

/** The places an extension can be put, and the attributes the host sets on the element there. */
export interface SlotAttributes {
  nav: Record<string, never>;
  'dashboard.widget': Record<string, never>;
  'ticket.panel': { 'ticket-id': string };
  'project.panel': { 'project-id': string };
  'run.panel': { 'run-id': string };
  'settings.section': Record<string, never>;
}
```
