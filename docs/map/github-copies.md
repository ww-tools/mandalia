# Copies on GitHub

**There:** each product's repository, private unless it is a library the person published (see libraries.md, "Libraries given out as packages": the page then must not say "private"). `crates/engine/src/github/copies.rs` sends, `crates/store/src/github.rs` keeps, `images/step/scan.mjs` looks for keys.

**Get there:** connect an account (Settings, GitHub). The loop looks every ten seconds, and at once after a switch or an answer.

**Try:** `cargo test github` (bare repositories on disk, `images/step/scripted-gh.mjs` as GitHub), or the scenario "private repository" with Docker. In a test instance the repositories are in the `<name>-github` volume under `github/`; a file `offline` or `rejected` there stands for no network or a refused sign-in.

**Changes made there:** when GitHub's main has commits the product lacks, sending stops and `copies.rs` asks "Bring the changes from GitHub into the product?" (under Needs you and under How it runs on the product's page; the home row shows the note when they do not fit). "Bring them in" runs `agreed`, then the ticket "Check the changes from GitHub" (label `from-github`), which starts at the checks. "Not now" asks again when there is more there, or with "Ask me about the changes again" there.

**Try the screens:** on the mock, `POST /test/github-changes {"key":"PDF","note":"Something was changed on GitHub…","ask":true}`, or `node tests/shots.ts github-changes`. For real: the scenario "made on GitHub".

**Goes wrong easily:**
- A yes is for the commit that was shown (`Sending.theirs`), never for whatever is there by then.
- Names and file names in the question come from anyone with access there: cut and shown as text only (`shown`).
- Signed out or offline at the yes: refused, or asked again shortly.
- A public product is searched for passwords and addresses too (`secretIn` in `images/step/secrets.mjs`, shared with `release/github.mjs` and libraries' packed files). A package named like a password (`pgpass`) is let through by its version, only in the package lists named there (not `yarn.lock` or `bun.lock`, whose lines were never taken for one).
- Signed out: nothing is sent. Home says nothing; a product's How it runs says GitHub is not connected and links to Settings, GitHub, which gives the reason.
- A failure is silent for a day, then `github_note` says it. What only the person can fix is said at once.
- A product with an open question is left out until it is answered.
- After a restart, everything comes from the product's row; a repository made just before is taken up again only if empty.
