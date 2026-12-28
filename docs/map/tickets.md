# Tickets and their steps

**What is there.** A board per product and a page per ticket (title, "What changed", description, "Finished when", steps). The loop in `crates/engine/src/tick.rs` picks what starts, `crates/domain/src/ladder.rs` what comes next, `crates/engine/src/steps.rs` does it.

**How to get there.** Board in the side bar, then a card. Code of the screen: `web/src/pages/ticket/`.

**Try it with Playwright.** `npx playwright test app.spec.ts` in `web/` runs against the mock server in `web/tests/mock/`, open a ticket at `/?ticket=PDF-4`.

**What easily goes wrong.**
- Who starts next is `next_place` (`crates/domain/src/tickets.rs`), for tickets, plans and sorting alike. A place is held by a ticket under way (also between steps and on hold) or a running plan or sorting step: whatever new kind of work takes room has to be counted into `taken` in `tick.rs`, or it overfills the computer. Try the line about a small computer with `POST /test/state {"takes_turns": 2}` (Home and Board).
- A check, a merge and a release need no Claude and go on while signed out or at the usage limit. A new step that needs none must not be caught by the `may` gate in `tick.rs`.
- Stopping, restarting (`tried_since`) and an engine restart: decide from the stored attempts, never from memory.
- A restarted ticket keeps its branch and its working copy unless something replaces both.
