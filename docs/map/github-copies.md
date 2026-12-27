# Copies on GitHub

**There:** each product's private repository. `crates/engine/src/github/copies.rs` sends, `crates/store/src/github.rs` keeps, `images/step/scan.mjs` looks for keys.

**Get there:** connect an account (Settings, GitHub). The loop looks every ten seconds, and at once after a switch or an answer.

**Try:** `cargo test github` (bare repositories on disk, `images/step/scripted-gh.mjs` as GitHub), or the scenario "private repository" with Docker. In a test instance the repositories are in the `<name>-github` volume under `github/`; a file `offline` or `rejected` there stands for no network or a refused sign-in.

**Goes wrong easily:**
- Signed out: nothing is sent and no product says anything; Settings, GitHub does.
- A failure is silent for a day, then `github_note` says it. What only the person can fix is said at once.
- A product with an open question is left out until it is answered.
- After a restart, everything comes from the product's row; a repository made just before is taken up again only if empty.
