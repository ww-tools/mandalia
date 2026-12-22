# Progress

The folder is a git repository since 2026-12-21 (branch `main`). Local commits are made only where the full `./check` passes; nothing is pushed until the owner says so.

## Where it stands (2026-12-22)

M0 to M3 are committed. M4 (API and CLI) and M5 (local forge, runner, scripted runtime) are built, connected and reviewed. `./check --fast`, the full `./check` (with the container end-to-end stage and the advisory checks) and `build/web.sh check` pass.

The gaps that the last round named (byte budget, unused exports, setup property tests, ids, gates offline, smart HTTP) are closed; what a test still does not show is written in the table. The app cannot yet be used to ask for work: the routes behind drafts are missing.

## Exit criteria, M0 to M5

"Shown" names what shows it. "Not shown" means no test shows it.

| Milestone | Criterion | State |
|---|---|---|
| M0 | `./check` passes; dependency-direction and no-names tests exist | Shown: `xtask all` (`deps`, `names`) inside `./check` |
| M0 (determinism) | complexity budget, lint sets, unused dependencies, structural rules with fixtures, pinned images, tests without network, time budget | Shown: `xtask budget`, clippy with denied lints, `xtask unused`, `rules/structure`, `xtask stack`, `check --network none`, `xtask timing` |
| M0 (determinism) | byte budget on agent-facing text | Shown in part: `a_text_over_its_budget_fails`, `a_text_without_a_budget_fails`, `a_stale_inventory_fails`; run by `xtask all` inside `./check`. Agent text written in Rust is not in the inventory |
| M0 (determinism) | unused exports fail the check | Shown: `an_item_no_other_crate_names_is_reported`, `a_file_no_mod_line_leads_to_is_reported` (Rust, in `./check`); `web/scripts/unused.test.mjs` (interface, in `build/web.sh check` only, not in `./check`) |
| M1 | property tests for invariants 1 to 5 and 10; no I/O or clock in `core` | Shown: `crates/core/src/properties.rs`, `rules/structure/core-is-pure.toml` |
| M1 (determinism) | newtypes, invalid transitions fail to compile, invariants written once | Shown: `compile_fail` doctests in `crates/core/src/model`, `crates/core/src/invariants.rs` |
| M2 | round trips; restore into a scratch root matches; newer schema fails with one message; schema golden | Shown: `every_kind_of_row_round_trips`, the `l28_` and `r05_` tests, `the_schema_after_all_migrations_is_the_golden_file` |
| M3 | a change ticket goes open to merged; invariants 6 to 9; crash at every effect boundary | Shown in simulation: `a_change_ticket_goes_from_open_to_merged`, `inv7_`/`inv8_` tests; crashes through hooks |
| M3 (determinism) | reference model, formal model of the attempt, replay, invariants after every step | Shown: `testkit` `t_model.rs`, `models/attempt.rs`, `replay_shows_where_a_problem_was_decided_and_saves_a_scenario`, the testkit world |
| M4 | CLI and API tests; OpenAPI drift | Shown: `crates/api/tests`, `crates/cli/tests`, `the_openapi_document_matches_the_kept_file` |
| M4 | `setup --defaults` writes a config that starts with no edits | Shown: `setup_defaults_then_serve_reaches_readyz_with_no_edits` |
| M4 | settings safety tests of 11-app section 7, against the API | Shown at kernel level: the `settings_safety_` tests and `a_setting_that_stops_the_start_is_undone_at_the_next_one`. There is no supervisor or native shell yet |
| M4 | property tests of the setup step logic (10-installer section 9) | Shown: `crates/setup/tests/props.rs` (finishes or stops at a named step; a finished install run again; stopped once or twice; after other answers; after anything done in the window). Limits: the engine check runs again on a second run; resuming the window from saved progress has no kept test; no case where the computer has a working environment key that setup generated |
| M4 | secret canary for config, database, logs, API | Shown: `secrets_a_canary_in_every_key_is_found_nowhere_but_the_store`, `the_sign_in_survives_a_restart_and_no_secret_is_logged_or_answered` |
| M4 (determinism) | fuzz of config, manifests, API input | Shown: `crates/config/tests/fuzz.rs`, `crates/core/tests/manifest_fuzz.rs`, `crates/api/tests/api/fuzz.rs` (short runs only) |
| M4 (determinism) | golden CLI help, output, OpenAPI | Shown: `the_help_of_every_command_matches_the_kept_file`, `json_prints_the_answer_unchanged_and_the_plain_forms_match_the_kept_files`, `the_openapi_document_matches_the_kept_file` |
| M4 (determinism) | ids in every log line and response | Shown: `every_answer_and_log_line_about_work_carries_its_ids`, `a_log_line_about_a_run_or_a_step_names_its_request` |
| M5 | in real containers, a scripted change is implemented, verified and merged on the local forge | Shown: `a_change_is_merged_and_its_step_is_closed_in` (one sample project, the practice agent) |
| M5 | killing the step container mid-run converges | Shown: `a_killed_step_container_is_not_the_tickets_fault` |
| M5 | killing the runner mid-run converges | Shown: `a_killed_remote_worker_converges_and_merges_once` (a worker on its own, same computer) |
| M5 | killing the kernel mid-run converges | Shown: `a_killed_kernel_converges_and_merges_once` |
| M5 (determinism) | fuzz of runner protocol messages | Shown: the `fuzz_` tests in `crates/runner/src/protocol.rs` |
| M5 (determinism) | gates run offline after `setup` | Shown: `a_change_is_merged_and_its_step_is_closed_in` asserts that every step container of that change was joined only to the network `none` (one sample project, the practice agent); `l08_a_role_that_only_reads_gets_a_read_only_project_and_no_network` |
| M5 (deliverable) | local forge with smart HTTP | Shown: `crates/api/tests/api/git.rs`, the adapters' `t_smart_http` tests, and a worker on its own with its own data volume in `tests/e2e` (ADR 0014) |
| M5 | stopping the kernel or a worker is clean | Shown: `the_stop_signal_of_the_system_...` in the cli tests, `a_stopped_kernel_and_worker_end_cleanly...` in `tests/e2e`. A stop during a backup is not (see below) |

R1, R10 and R11 also have container tests (`r01_`, `r10_`, `r11_` in `tests/e2e`). R1 uses 2 hung and 24 waiting requests.

## Tests (container, 2026-12-22)

Fast check: 1254 passed, 0 failed, 8 ignored (the long runs); median 123 to 144 s of the last five while other builds ran on the same machine, about 80 s on a quiet one (budget 240 s; the spec target is 90 s). Full check: 1273 passed, 0 failed (the fast ones, the 8 long runs and the 11 end-to-end tests). Interface: 589 tests in 42 files.

Listed tests per crate: domain (core) 333, setup 176, config 101, xtask 101, api 89, wire 86, testkit 81 (8 of them long), adapters 69, engine 65, store 55, runner 43, cli 31, agents 15, e2e 11, shell 4, onefile 0.

The end-to-end stage takes three to five minutes. `sh build/e2e.sh chaos MINUTES` kills kernel, worker and steps at random; its last run (3 minutes) published all 9 changes once with every invariant holding. It is not part of `./check`; the 30-minute run of acceptance has not been done.

## Rule trace

`rules/trace.toml`, `docs/trace.md`. Claimed in part: R4, R12, R19, R22, R26, L9, L28, L29. Pending: L1, L2, L13, L16, R30.

## Remaining differences between the kernel's API and the interface (web/CONTRACT.md, web/src/api/types.ts)

| Route or field | The interface expects | The kernel |
|---|---|---|
| `POST /drafts`, `GET /drafts/{id}`, `/start`, `/revise`, `DELETE /drafts/{id}` | asking for work in plain words | missing |
| `POST` and `GET /projects/{id}/onboard`, `/onboard/accept` | project setup proposal | missing |
| `DELETE /projects/{id}` | stop using a project | missing |
| `GET /catalogue`, `/themes`, `/modules`; `POST /modules/{id}/enable`, `/disable` | setup choices, themes, modules | missing |
| `POST /upgrade/check`, `/upgrade/approve`, `POST /restart` | upgrades and restart | missing |
| `GET /tickets/{id}/diff`, `/runs/{id}/artifacts`, `/heartbeat`, `/code-host/repos` | Advanced views, code host | missing |
| module files, `/apps` and `/m` gateway | modules and services | missing |
| `GET /status` `banners` | may include `upgrade_ready` | never sent |
| `GET /needs-you` `files_changed` | a number | null |
| `GET /activity` `project`, `project_name` | text | null for events with no project |
| `GET /services` `project`, `route` | text | may be null |
| `GET /attempts/{id}` `workspace`; ticket attempts `ticket`, `started_at` | text | may be null |
| `GET /secrets` `fingerprint`, `GET /about` `checks` | not declared | sent as well |
| errors `code` | the listed codes | also `not_available_yet` |

The built interface has not been run against the real kernel.

## Open gaps

Work and engine:
- Per-ticket ordering: a close can be asked for before a waiting open is tried again (a late open for a finished ticket is skipped).
- After the computer's clock is set far back, new actions may wait as long as the jump (read in the code, not tested).
- A stop during a backup takes longer than 3 s and a second stop signal is ignored.
- A hung forge holds the tick up to the call timeout; 16 hung calls for different tickets stop all work (`max_in_flight`).
- Outage timing is in memory only; restarts less than five minutes apart keep resetting it. A repeated incident keeps its first detail.
- Replay needs tick 0 still recorded: no starting state is stored.
- Credentials in an adapter's error text would go into incident details unredacted: that adapters keep them out rests on prose.

API, secrets, network:
- A worker may name any stored hash as the file of its report, and may still store a file for its own attempt after it has ended. A push that arrives late is still applied.
- A git answer (up to 256 MiB) is held in memory for a worker that does not read it. A push is capped at 64 MiB.
- A push refused before its body is read (not signed in, not allowed) may show as a broken connection once; the next request says why.
- Redaction is exact match: encoded or escaped forms and values under 6 characters pass; replaced keys are forgotten at a restart; ticket text and worker labels are not redacted.
- `runner_listen` may name a non-loopback address, over plain HTTP. The Origin check does not compare ports. An open stream outlives its sign-in.
- Worker tokens cannot be revoked and do not expire; attempt logs are never deleted.
- An existing data folder with loose permissions is not tightened; Windows permissions are not set.
- The sign-in cookie is named `session`; two installations on one computer would sign each other out (inferred, not reproduced).
- `Settings::sync` and the doctor's repair ignore a refusal from the engine.
- `personal.toml` keeps no history; a settings change is not an audit event (11-app section 5).
- "Ask for changes" is two commands, not atomic.
- A setup step marked not optional can be skipped (two of them cannot be completed yet).
- A key named by an account that another account creates in a later setup step still depends on the order of the accounts. A run with changed answers and no name keeps the old name. `applied.json` holds a hash of the last answered name.
- Some words shown to a person are not plain: "incident", "tick", "scenario", "git", "branch", "commit", "container engine", "Fingerprint".

Runner, forge, containers:
- After a restart the worker's orphaned containers can run for up to one collect interval, and `runner_lost` is late.
- Caches are shared between requests and writable by checks that run a change's own code.
- A report the kernel refuses as too large is dropped and the step retried as lost.
- Silence detection looks at 100,000 files and is fooled by a file dated in the future.
- Coverage matches paths by suffix and reads 100% when no added line is measured.
- Import copies the source's `t/*` branches; salvage refs and moved-aside `.old-*` code copies are never removed. A timed-out `git` can leave helpers. A push of a damaged commit is retried until the deadline.
- The workspaces and salvage refs of a worker with its own data folder are never cleaned. A worker that shares the data volume may hold `git` locks that the kernel clears at a restart.
- A worker that cannot start only writes a log line; requests wait with no incident.
- Code host services and accounts other than the practice one have no adapter.
- A hard kill or an engine restart during the end-to-end stage leaves containers and volumes that nothing sweeps.
- `web/mark-test.html` is built into `web/dist` and so goes into the kernel image.

Older:
- setup: its pages do not read their values from `config.toml`; no installer SHA-256 or signer pinned; the engine proof reports not available until the package carries one; uninstall that is itself killed loses the printed list of credentials to revoke.
- `wire`: `stop()` cannot end a handler still running after its grace period, and waits for a half-sent body up to the read limit; no handler time limit; the Windows named pipe has never run.
- config: cross-key rules run in a second round; the environment cannot override block fields.
- models: no liveness under fairness; no scenario tests derived from model traces; no cancel or heartbeat-reply messages; no concurrent merge candidates; no failed rollback step.
- `xtask`: does not catch a public type alias that leaks a confined crate; the unused-export check does not see a name shared by two items, unused fields and variants, or modules declared inside a function. Unused exports of the interface are not part of `./check`.
- Agent text written in Rust (`runner/src/agent.rs`) is not in the inventory, per-brief manifest budgets have no upper bound, and the root instruction file has no ceiling.
- Advisory database: plain `git clone`, no signed commit; yanked-check errors do not fail.
- `webpki-roots` carries CDLA-Permissive-2.0; accepted by the owner on 2026-12-21.
- cargo warns about the unused `workspace.package.license`.
- Budgets are re-measured with `--update`, not reviewed for fit: kernel crates are far above the original plan.

## Where the tree differs from ADR 0006

- `toml` and `sha2` are also used by `domain`; the ADR lists other crates (`stack.toml` records the reason).
- `rcgen` is a test-only dependency of `wire`, not in the ADR.
- The release gate is in `build/build.sh` and `MANDALIA_RELEASE=1 ./check`, not `build/release.sh`.
- `build/refresh.sh` reports newer digests and versions and leaves re-pinning and the check to the person.
- `getrandom 0.2` is still in the lock (transitive).
- The Rust toolchain's `review_by` is 2027-01-07 (a warning now).

## Assumptions

- The fast check does not compile the Windows-only code; the full check does (clippy for `x86_64-pc-windows-gnu`).
- The setup program's engine proof runs an image by id with `--pull never`.
- `setup`, `cli`, `shell` and `agents` keep their older exemption from the product-name-once rule where `rules/names.toml` gives it.
- Domain `apply` raises `now` to the state's clock.
- Models assume what their file headers list.
- The practice agent's step gets no network although the builder role allows one (ADR 0010).
- `crates/core/src/*.rs` are LF (`.gitattributes`).

## Not verified

- Nothing ran on a real Windows host: the release build, the one-file installer, `wire`'s named pipe, the store's lock and rename behaviour, Windows-only setup code. Windows code is only linted for `x86_64-pc-windows-gnu`.
- `check.ps1`, `build.ps1` and the release build were not run.
- End to end ran on one machine (Docker 29.9 with the containerd image store); not with the older image store. A project's own step image and the interface inside the kernel image have no container test. `--listen-all` is not refused outside a container.
- Real HTTPS to a real provider; real forges.
- The browser page tests (`web.sh browser`) were not run since the Node change.
- Sign-in words absent from incidents; an assignment ending while a push runs or waits; a kernel restart during a fetch (unit test only); two pushes at once.
- Long fuzz runs, the soak of 10,000 tickets and the 30-minute chaos run.

## Next

- M6: the software-factory flow (the six roles, verify and review, merge queue, questions, budget) and the Claude Code runtime adapter; with it the draft and onboard routes.
- M7: the GitHub forge and its setup step.
- M8: workflows, schedules, service supervision and the gateway.
