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
