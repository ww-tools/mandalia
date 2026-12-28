# mandalia

Turns a person's idea into a working product: interview, plan, tickets, Claude Code builds them, a portal opens the result. Rust engine in `crates/`, browser app in `web/`, product template in `template/`, step image in `images/step`, briefs in `roles/`.

Changes to mandalia are tickets of the product MAND in mandalia itself; `~/mandalia/mandalia` holds the current code. In a ticket's sealed step there is no Docker: check with `sh check --sealed`, do not name a scenario of `tests/scenarios.mjs` as a finished test, but do add one when behavior of the whole system changes. Only packages in the current `Cargo.lock` can be used there. `release/update.sh` then runs everything and makes the release.

Outside a ticket: `./check --fast` while working, `./check` before a commit to main. `tests/up.sh NAME PORT scripted` starts a separate instance with a stand-in for Claude; `tests/down.sh NAME` removes it.

`node release/github.mjs` (`--dry-run` first to look) sends every finished change on main to GitHub as its own pull request and merges it: run it on the person's computer, signed in with `gh auth login`, with mandalia running. It is the owner's standing yes; nothing is asked. It stops before sending when a ticket's last review was not good or when a new commit holds a secret or personal data; a commit that holds one has to be rewritten, taking it out in a later commit is not enough. The repository's address is in `release/repository`.

`release/auto.mjs` releases by itself, with the owner's standing yes to publishing: when something a person gets is new and the last release is 20 hours old, it runs `release/update.sh` in a copy of main, installs, sends the code and publishes. It waits for a MAND ticket only when that one is being built or about to be and waits, directly or through others, for a finished ticket that is not released yet, and at most until 48 hours after the last release. An urgent repair waits neither for such a ticket nor for the 20 hours. The next number is counted from the installed version when that is higher than main's; `release/update.sh` started by hand does not look at what is installed, so in that case the number has to be given to it. It runs on the person's computer, outside mandalia, signed in with `gh auth login`, with mandalia running, and on Windows from Git's `sh`:

    MANDALIA_KEY=/path/to/key.pem node release/auto.mjs

When the installer fails or a product that opened before stays closed, it writes back `.env` and `compose.yaml` of `~/.mandalia` as they were before (copy in `~/.mandalia-release/before/`, owner only, removed when the release ends) and starts them. The new version stays only when the one before does not start, for one after a new step in `crates/store/migrations`; when neither starts, the ticket is filed by a later run. The `mandalia` command, shortcut, plugin and uninstaller stay the new ones. Putting back has not been tried with Docker or on Windows.

- `--dry-run` added says what it would do and why, and changes nothing.
- After three failed releases in a row it stops. When the cause is gone, start it once with `--again`.
- Its log (the last 30 runs), record and lock are in `~/.mandalia-release/`; the log is the file `log`.

No check catches these:
- Never open, copy or log what is in the `mandalia-claude` volume. Never paste or store a Claude token.
- Never accept Anthropic's or Docker's terms, or sign in, for the person.
- Only objects labelled `mandalia.name` may be touched in Docker.
- A limit on what Claude returns belongs in `crates/domain/src/results.rs`, which also writes it into the brief.
- Words on ordinary screens are ones a beginner knows. No commit, branch, container, token.
- `docs/decisions.md` records where the build differs from the specification, and why.

## Learned here

- mandalia's repositories are bare, test repositories mostly are not. Git commands that need a work tree (`add`, `rm --cached`, `read-tree --prefix`) pass alone in tests and fail for real: go through `git::with_index` and test against a bare clone too.
- A ticket with `takes` has no build and no review on its usual way (`ladder::next_update`). What asks for a review of every ticket, as `release/github.mjs` does, has to allow for it. Attempts from before a fresh start stay in `ticket show`: judge a commit by what came before its own merge (`output_commit`), not by the ticket's last review.
- How an update ticket ended is never read from one nearby sign. "Main has the copy" is not "the product has it": between the merge and a release that starts they differ, so compare with the copy in `released_commit` (`Use::runs`). "A closed ticket names this version" is not "it was dealt with": only a ticket the person dropped (still with `takes_tree`; a close by mandalia clears it) or undid refuses a version. Undo leaves the ticket Done: ask `store.undone()`. And a rule about a version is asked wherever a version gets in (filing, renewing, starting afresh, the start of the ticket), through one function: asked only where a ticket is filed, a refused version went in whenever another ticket was open.
- Merging a branch that is main itself makes an empty commit, and `release/github.mjs` stops at a commit without files. A step that has nothing to add returns without a commit.
- Docker's own range for a new network is so large that about 30 use up its supply. Make networks only through `Docker::network`, which gives each a `/27`; `compose.yaml` declares its two as `external` and `mandalia networks` makes them first. Compose with a fixed `subnet` would instead choose no other range when one is taken, and would make existing networks anew. Removing a container leaves its network and the range with it, and `docker network prune` passes over one the engine is still on: give up both with `Docker::close`.
- The tests of `release/github.mjs` (`engine/src/installing.rs`) copy the files it needs one by one: a new import from `release/` has to be added there.
- `release/github.mjs` searches this repository for keys too, so a test that needs one puts it together at run time.
- A version's files are built before its checks run, so `tree_dir` existing does not mean it passed (`passed_before` does). Main can hold what no check saw: changes from the folder or from GitHub.
- The copies' sender only asks GitHub when main differs from what was sent, and once after a start. A restored backup looks sent; whatever clears the way for a new question has to make the product due (`github_sent` null, or out of `looked_at`).
- The copies' sender runs beside the person's clicks: it must not write `github` or `github_allowed` (`store/src/github.rs`, `save_mirror`), or it undoes a switch or an answer.
- `roles/build.md` and `roles/plan.md` are within a few bytes of the limit in `every_brief_stays_short`: a new line there means shortening others, and some tests look for exact words in them.
- A library's `design/drift.mjs` is run by three things that must call it the same way: `images/step/check.mjs`, `check` and `libraries/leftovers.rs`. The form of what it prints is in `docs/map/libraries.md`.
- How Claude Code behaves with helpers cannot be read off its documentation; run the pinned version against a stand-in API (`ANTHROPIC_BASE_URL`). In 2.1.358: several `result` lines in one run; `usage` covers only the last stretch and no helper, `modelUsage` and `total_cost_usd` cover all; a command the worker itself left running in the background keeps `claude -p` alive whatever `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS` says. Nothing is printed after `result` until that command ends, which wakes the worker; so `rest_after` (`engine/src/steps.rs`) ends a step that is silent after an answer, and a limit that ends a step still reads what it had said (`stands`). A background helper's answer prints nothing until it is whole, `--include-partial-messages` or not, so silence is no sign of a hang while one is at work.
- A bare `cargo test` writes the types for the browser into `crates/*/bindings/`; `sh check --sealed` sets `TS_RS_EXPORT_DIR`. Do not commit those folders.
- `tests/scenarios.mjs` needs Docker, so a ticket cannot run a scenario it writes: the release is its first run. Its scenarios share one instance, so the stand-in must be told which product is meant (never the first in `/in/libraries`), and what it writes into a product must pass the template's checks (`biome format`).
- Each migration needs a number of its own. Two `0008_` files passed every check (none has a database) and stopped mandalia from setting up or updating one. A ticket built beside another takes the same next number: after every join with main, number your own after main's newest and leave main's as they are.
- No step has a database, so no check runs any SQL. For a change to `crates/store`, fetch `@embedded-postgres/linux-x64` into a folder outside the product (run its `scripts/hydrate-symlinks.js`, then `initdb` and `pg_ctl`) and try the real functions from a temporary test in `crates/engine` (it can make an `Engine`; add `sqlx` to its dev-dependencies). Remove both again.
- Who set a field has to be forgotten when it becomes empty, or what mandalia fills in next counts as the person's for good. The trigger `empty_is_nobodys` (migration 0012) does it for every way of emptying one.
- mandalia's own product has versions too but writes none of them: what counts as finished there is the running version number (`Store::finished_through`), not a row the person filled in.
