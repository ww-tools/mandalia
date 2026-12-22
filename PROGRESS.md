# Progress

The folder is a git repository since 2026-12-21 (branch `main`). Local commits are made only where the full `./check` passes; nothing is pushed until the owner says so.

## Current milestone

M0 (skeleton), M1 (core domain), M2 (store) and M3 (engine and simulation) are done against their exit criteria, with the gaps listed below. Next: M4, the API and CLI on top of `wire`.

`sh ./check --fast` and the full `sh ./check` pass (integration of 2026-12-21, after the stack, store, engine and wire work). `sh build/web.sh check` passes on Node 26 (584 tests). The ten-minute page tests last passed (70) before the integration; they were not run again.

- M1: property tests for invariants 1 to 5 and 10 (`crates/core/src/properties.rs`), no I/O or clock in `core` (`rules/structure/core-is-pure.toml`). Follow-up closed: dropped services and schedules are removed on a manifest change; `Command::Prune` with a retention policy; a default answer is logged with the kernel as actor; a stale `MainMoved` sha is held until a second report repeats it; an incident for a step heavier than any runner; task-pipeline scenarios.
- M2: `store` (SQLite, WAL, `synchronous=FULL`, STRICT tables, forward-only migrations with a backup first, blobs, outbox, history, backups that restore and compare). Exit criteria shown by `every_kind_of_row_round_trips` and the round-trip property test, the `l28_` restore test, and the `r05_` newer-schema tests.
- M3: `engine` (nine-phase tick with a failure boundary, outbox executor threads, incidents, housekeeping, replay) and `testkit` (fake clock, forge, host, runtime, runner; world that checks every invariant after every step; reference model; scenarios R1 to R20; replayable scenario files). Exit criteria shown by `a_change_ticket_goes_from_open_to_merged`, the `inv7_`/`inv8_` tests in `engine` and `testkit`.
- Stack (ADR 0006) applied: Debian 13 and Rust 1.100.1 by digest, edition 2024, the dependency lines of the ADR, `wire` (the only crate that names tokio, hyper or rustls; a structural rule enforces it), `stack.toml` with `xtask stack`, `cargo audit` and `npm audit`, `build/refresh.sh`. `setup` now uses `wire` (tiny_http and ureq are gone from the lock).

## Done

- Workspace members: `domain` (in `crates/core`), `agents`, `config`, `store`, `engine`, `wire`, `adapters`, `api`, `runner`, `setup`, `cli` (binary `mandalia`), `shell` (binary `mandalia-app`), `testkit`, `xtask`. `adapters`, `api` and `runner` are still one-line skeletons.
- `./check` (POSIX sh), `check.ps1`, `build/check.sh`; xtask checks for dependency direction, names, structural rules with fixtures, unused dependencies, licences, the complexity budget, the rule trace and the stack table.
- `config` crate (ADR 0005), `setup` rework (A27), formal models (ADR 0004), ADRs 0000 to 0006: as before.
- Integration fixes (2026-12-21, this round): the setup wizard now waits a moment for its page handler instead of answering 503 to a request that arrives between bind and serve (a race the tests hit); the setup flow tests give each test process its own block of ports (two processes started at the same port); `build/build.sh` refuses a release when a date in `stack.toml` has passed; trace and budget re-measured.

## Test counts (workspace, container, 2026-12-21)

| Crate | Tests |
|---|---|
| domain (core) | 318 unit, 7 doc |
| config | 92 (27 unit, 24 files, 29 review, 12 settings) |
| setup | 152 (86 unit, 4 door, 26 fake, 10 flow, 2 pure, 9 review, 15 same) |
| store | 47 |
| engine | 38 |
| wire | 79 (78 unit, 1 leaks) |
| testkit | 70 (58 unit, 3 ignored long runs, 12 model tests) |
| agents | 15 |
| xtask | 72 |
| shell | 4 |
| web (interface) | 584 in 41 files |

The fast check takes a median of 51 s over its last five runs (budget 240 s; the spec target is 90 s).

## Rule trace

`rules/trace.toml` and `docs/trace.md`. Claimed only in part (`[partial]`): R4, R11, R12, R19, R22, R26, L28, L29; each names its gap. Pending (nothing claims them): L1, L2, L7, L8, L9, L13, L14, L16, R30.

## Next

- M4: API and CLI on `wire` (HTTP API, tokens and roles, event stream, OpenAPI, CLI as a client, `serve`, `config check`).
- The engine needs from `domain`: a `Command::RecordIncident` (the engine now writes incidents through `State::restore`, which is a workaround), and from `store`: a reader for replay rows (the engine keeps only an in-memory ring, so an incident's tick range can point past what memory holds after a restart).
- The engine does not yet poll the forge for `MainMoved` (spec phase 1); the simulation plays it.
- Add `retention` to `config` (the engine uses the defaults) and have the engine send `Command::Prune` (it does, hourly, through housekeeping) and `forget_keys_before` (also housekeeping).

## Open gaps

- Per-ticket ordering keeps one forge call in flight per ticket, but an earlier effect that is waiting out its backoff does not hold back a later one for the same ticket: a close can be asked for before the open is tried again.
- The forge is asked where `main` is at the start of each tick, outside the lock; a forge that hangs holds the tick for up to the call timeout. Merges that answer "the base moved" ask again at once.
- A saved run that holds the old `note` rows (the two files under `scenarios/`) is played by `legacy_note` with the old release's rules; nothing writes such a row any more.
- `web/src/api/mock/schema.ts` mirrors the settings and does not yet list the four `retention.*_days` keys.
- Adapter timeouts in the engine use real time, not the injected clock.
- Windows named pipe in `wire` (server and client) compiles for windows-gnu but has never run.
- Server `stop()` in `wire` cannot end a handler still running after its grace period; a peer that reads a big answer a trickle at a time is not cut by `write`; a handler has no time limit.
- `wire` re-export and public-signature checks: `xtask stack` catches `pub use` of a confined crate, not a public type alias or function that returns one. `production_code` in the structural rules stops reading a file at its first `#[cfg(test)]`.
- No signed or pinned commit for the advisory database (plain `git clone`); `cargo audit` yanked-check errors are printed, not failing.
- setup: its pages do not read their values from `config.toml`; no installer SHA-256 or signer pinned; no step image id; the engine proof reports not available until the package carries one; uninstall that is itself killed loses the printed list of credentials to revoke. The wizard handles four requests at once (it was one); a body over 64 KiB now gets 413, not 400.
- config: cross-key rules run in a second round; the environment cannot override block fields.
- models: no liveness under fairness; no scenario tests derived from model traces; no cancel or heartbeat-reply messages; no concurrent merge candidates; no failed rollback step.
- `webpki-roots` carries CDLA-Permissive-2.0; allowed in `rules/licences.toml`; accepted by the owner on 2026-12-21.
- cargo warns on every run of unused workspace dependencies (`adapters`, `api`, `runner`, `testkit`) and the unused `workspace.package.license`; they do not fail the check.
- The container end-to-end stage does not exist.
- Budgets were re-measured with `--update`, not reviewed for fit: every kernel crate is far above the original plan.

## Where the tree differs from ADR 0006

- `toml` and `sha2` are also used by `domain` (crates/core); the ADR lists other crates. `stack.toml` records the reason; the ADR text should be updated.
- `rcgen` is a test-only dependency of `wire`; the ADR does not list it.
- The ADR names `build/release.sh`; the release gate is in `build/build.sh` and in `MANDALIA_RELEASE=1 ./check`.
- The ADR says refresh re-pins digests and runs the full check; `build/refresh.sh` reports newer digests and versions and tells the person to run the check.
- `getrandom 0.2` is still in the lock (a transitive dependency); `getrandom 0.4` is ours.
- Rust toolchain `review_by` is 2027-01-07 (a warning now).

## Assumptions

- The fast check does not compile the Windows-only code; only the full check (clippy for `x86_64-pc-windows-gnu`) does.
- The setup program's engine proof runs an image by id with `--pull never`; no code passes `pull` or `build`.
- Legacy crates `setup`, `cli`, `shell` and `agents` are deliberately outside the product-name-once rule.
- Domain `apply` raises `now` to the state's clock, so time never goes backwards inside a state.
- Models assume what their file headers list; the engine must implement those.
- Line endings: `crates/core/src/*.rs` are LF (`.gitattributes` says LF).

## Not verified

- Nothing ran on a real Windows host: the release build, the one-file installer, `wire`'s named pipe, the store's lock and rename behaviour, the setup code that is Windows-only.
- The e2e stage (none exists).
- Real HTTPS to a real provider (all tests use local servers); real forges.
- A killed real process: crash tests use hooks and file copies.
- The PowerShell scripts were run only for `web.ps1 audit`; `refresh.ps1` ran against a stand-in program.
- The page tests (`web.sh browser`) were not re-run after the Node change in this integration.
- `crates/shell` and `crates/cli` run no test against the new wizard server beyond compiling and the workspace tests.
