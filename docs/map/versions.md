# Versions

**What is there.** A product's releases are its versions (`releases` table, `crates/store/src/versions.rs`). Which ticket goes into which, and which version is due, is pure: `crates/domain/src/versions.rs`. `crates/engine/src/versions.rs` looks every ten seconds, writes the number (`versions/files.rs`), runs the checks as a `version` step without a ticket, tags `v0.2.0` and starts it. `github/copies.rs` sends the tags.

Every ticket but an epic is put into a version by `Store::place_releases`, also a set-aside or finished one. mandalia's own versions are finished by the running version number, once its main holds the commit "Version x.y.z" (`finish_own` in `engine/src/fields.rs`): what was merged after that commit moves to the next version. `release/auto.mjs` then says what went out (`mandalia release done`).

A library's package gives its changes numbers of their own in the same table (`package_only`, libraries.md). They are no versions here: read versions through `Store::releases`.

**How to get there.** Home and a product's page show the number; the page's Releases shows the versions and what is new in each (product-page.md). A ticket's "Version" field. `mandalia status`.

**Try it with Playwright.** `npx playwright test versions` in `web/` (mock server). Petal's `Select` is a native one: `selectOption`, not a click on an option. The engine side needs PostgreSQL and Docker.

**What easily goes wrong.**
- Empty: no finished version, no number anywhere. A version without tickets, or with only dropped ones, holds no higher one back.
- Error: checks that fail with the number written are said under problems; the same main is not tried again. A tag someone else made is never moved; the version is then finished without one.
- Copied product: `adopt` keeps the other product's tags and "Version " commits. One is this version's only when it holds the work of its tickets, or its first parent is the main this attempt started from (`attempts.input_commit`; `is_write`); else the tag stays, the version is recorded without one, and `copies.rs` does not send it (tag and `commit_hash` differ).
- Restart: the step decides from main, the tags, the rows and the attempt's `input_commit` (main before the write), so it can run again from any point. When no ticket changed the product, that commit is all that shows the write is its own: never replace it with the write (`version_step` keeps it when main already is the write). It is also how `keep_version` knows which main was tried, so an attempt that has none yet notes main even then.
- Stopped product: a version is numbered, tagged and recorded as released but not started (`Engine::release` with `keeps_stop`, `versions::starts`). The released commit must still follow main, or the next version is never due and Start opens the older one. `run_state` is read again around the start, as the person may press Stop during the checks or the start.
- A version from before (all its work closed before `products.versions_from`) is only tagged, at its last ticket, with that ticket's closing time.
