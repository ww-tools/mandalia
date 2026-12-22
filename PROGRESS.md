# Progress

The folder is a git repository since 2026-12-21 (branch `main`). Local commits are made only where the full `./check` passes; nothing is pushed until the owner says so.

## Where it stands (2026-12-22)

M0 to M6 are built. M6 is the flow from a sentence to merged work (six roles, checks, review, merge queue, questions, budget) and the Claude Code adapter. It is shown with the practice agent, recorded fixtures and stand-ins; the real AI program has never been run.

## M6

| Criterion | Shown by |
|---|---|
| The scenarios of 07 section 4 that M6 answers for | the tests named `r01_` to `r29_` (`docs/trace.md`). The supervisor half of R5, R21, R22, what R23 prints, R25 to R27, R30 and the installer's smoke run of R29 belong to M10 and M11 |
| Role tests of 12 section 7 | the checker's defect tests and `every_role_and_variant_has_its_golden_brief` in `agents`, `fuzz_agent_results`, the role suite in `tests/e2e/tests/roles` |
| Claude Code adapter passes the runtime and role suites | `claude_code_does_what_every_runtime_has_to`, `l08_every_role_is_held_to_its_limits_with_the_claude_code_runtime`, on fixtures written by hand. The live smoke test was skipped |
| Set-up of an AI account: sign-in, probe, proposal, terms | `crates/api/tests/api/accounts.rs`, `crates/setup/tests/flow.rs`, against a stand-in |
| The program is installed and signs in (A30, A31) | `a_program_is_installed_after_its_terms_and_says_why_when_it_cannot_be`, `a_sign_in_shows_the_link_takes_the_code_and_the_code_is_nowhere`, against a local server and a stand-in |
| R24 | the `r24_` tests |
| Merge queue model, fuzz of results and stream | `models/merge_queue.rs`, `fuzz_agent_results`, `fuzz_pieces_of_a_stream_are_read_the_same_however_they_arrive` |
| Files a step opened; findings and eval cases; brief version | `a_file_nobody_opened_is_reported_once_for_the_kernel_project`, `l24_an_evaluation_case_keeps_every_rounds_findings_also_after_a_rewrite`, the other `l24_` tests, `r20_` |
| In real containers | `tests/e2e`: a sentence becomes merged changes over two kernel kills; the built interface is driven in a browser against the real kernel |

## Simplification pass (09 section 2.17)

Lines / branches / public items, code outside tests, before and after:

| Crate | Before | After |
|---|---|---|
| api | 9936 / 766 / 195 | 9931 / 765 / 195 |
| config | 2805 / 297 / 101 | 2782 / 297 / 97 |
| agents | 593 / 76 / 17 | 587 / 76 / 16 |
| engine | 2380 / 185 / 71 | 2313 / 181 / 70 |
| setup | 8138 / 818 / 249 | 8139 / 818 / 249 |
| core | 16293 / 1499 / 472 | the same, one item made private |
| adapters, cli, onefile, providers, runner, shell, store, testkit, wire, xtask | unchanged | unchanged |

Interface lines outside tests: 21846 before, 21799 after.

Deleted: replay of a note row no release wrote; a second money type, a second copy of the limits and cost ceilings, a second network type; the fake computer from the released set-up crate (now behind `test-hooks`); 37 words no page used and one unused style; helpers written twice in tests and in the API's shapes.

Examined and kept: the result types and the brief version (already single); settings no one reads and traits with one implementation (none found); test pairs for one rule (each shows something of its own); the publishing choice, which the settings file and the engine each name in their own words; two helpers of one to three lines written twice in the interface; fields only serde or a page reads. Comments and unreachable branches were not searched file by file, so the pass is small.

## Exit criteria, M0 to M5

"Shown" names what shows it. "Not shown" means no test shows it.

| Milestone | Criterion | State |
|---|---|---|
| M0 | `./check` passes; dependency-direction and no-names tests exist | Shown: `xtask all` (`deps`, `names`) inside `./check` |
| M0 (determinism) | complexity budget, lint sets, unused dependencies, structural rules with fixtures, pinned images, tests without network, time budget | Shown: `xtask budget`, clippy with denied lints, `xtask unused`, `rules/structure`, `xtask stack`, `check --network none`, `xtask timing` |
| M0 (determinism) | byte budget on agent-facing text | Shown in part: `a_text_over_its_budget_fails`, `a_text_without_a_budget_fails`, `a_stale_inventory_fails`; run by `xtask all` inside `./check`. Agent text written in Rust is not in the inventory |
| M0 (determinism) | unused exports fail the check | Shown: `an_item_no_other_crate_names_is_reported`, `a_file_no_mod_line_leads_to_is_reported` (Rust, in `./check`); `web/scripts/unused.test.mjs` and `npm run lint:unused` (interface, run by `./check`) |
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

`cargo test --workspace`: 1730 listed, of which 8 long runs are skipped; per crate: domain (core) 462, xtask 145, adapters 129, wire 128, api 123, testkit 125, setup 183, config 102, runner 86, engine 84, store 58, cli 48, agents 24, e2e 20, providers 9, shell 4. Interface: 732 tests in 48 files, and 110 page tests in a browser.

The fast check's time is judged by `xtask timing` against 240 s (the spec target is 90 s). The interface's checks now run beside the Rust ones; the median has not been measured again. One sample of the Rust stages after a change to `core`, with other builds running and without the interface checks beside them, took 137 s.

The end-to-end stage takes five to six minutes. `sh build/e2e.sh chaos MINUTES` kills kernel, worker and steps at random; the 30-minute run of acceptance has not been done.

## Rule trace

`rules/trace.toml`, `docs/trace.md`. Claimed in part and pending are named there with the milestone that builds the rest.

## What the interface asks for that the kernel does not have

`GET /themes`, `GET /modules`, `POST /modules/{id}/enable` and `/disable` (M9); `POST /upgrade/check`, `/upgrade/approve`, `POST /restart` (M10); `GET /code-host/repos` (M7). `GET /needs-you` sends `files_changed` as null. Module files and the gateway for services come with M8 and M9.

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
- A setup step marked not optional can be skipped (the code host and the live run of the last step cannot be completed yet).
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
- A code host other than the local one has no adapter (M7). Claude Code is the only real AI runtime, and it has never run live.
- A hard kill or an engine restart during the end-to-end stage leaves containers and volumes that nothing sweeps.
- `web/mark-test.html` is built into `web/dist` and so goes into the kernel image.

Older:
- setup: its pages do not read their values from `config.toml`; no installer SHA-256 or signer pinned; the engine proof reports not available until the package carries one; uninstall that is itself killed loses the printed list of credentials to revoke.
- `wire`: `stop()` cannot end a handler still running after its grace period, and waits for a half-sent body up to the read limit; no handler time limit; the Windows named pipe has never run.
- config: cross-key rules run in a second round; the environment cannot override block fields.
- models: no liveness under fairness; no scenario tests derived from model traces; no cancel or heartbeat-reply messages; no concurrent merge candidates; no failed rollback step.
- `xtask`: does not catch a public type alias that leaks a confined crate; the unused-export check does not see a name shared by two items, unused fields and variants, or modules declared inside a function.
- Agent text written in Rust (`runner/src/agent.rs`) is not in the inventory, per-brief manifest budgets have no upper bound, and a byte budget has no upper bound.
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

- The real Claude Code program: every flag, sign-in, usage limit and download (ADR 0011 and 0013 list each).
- Nothing ran on a real Windows host: the release build, the one-file installer, `wire`'s named pipe, the store's lock and rename behaviour, Windows-only setup code. Windows code is only linted for `x86_64-pc-windows-gnu`.
- `check.ps1`, `build.ps1` and the release build were not run.
- End to end ran on one machine (Docker 29.9 with the containerd image store); not with the older image store. A project's own step image has no container test. `--listen-all` is not refused outside a container.
- Real HTTPS to a real provider; real forges.
- Sign-in words absent from incidents; an assignment ending while a push runs or waits; a kernel restart during a fetch (unit test only); two pushes at once.
- Long fuzz runs, the soak of 10,000 tickets and the 30-minute chaos run.

## Next

- M7: the GitHub forge and its setup step.
- M8: workflows, schedules, service supervision and the gateway.
