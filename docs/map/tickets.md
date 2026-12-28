# Tickets and their steps

**What is there.** A board per product and a page per ticket (title, "What changed", description, "Finished when", steps). The loop in `crates/engine/src/tick.rs` picks what starts, `crates/domain/src/ladder.rs` what comes next, `crates/engine/src/steps.rs` does it.

**How to get there.** Board in the side bar, then a card. Code of the screen: `web/src/pages/ticket/`.

**Try it with Playwright.** `npx playwright test app.spec.ts` in `web/` runs against the mock server in `web/tests/mock/`, open a ticket at `/?ticket=PDF-4`.

**Every field.** `domain::fields::missing` says what a ticket lacks (`Ticket.lacks`, `ticket list --missing`). `Store::settle` fills what code can (due date, version, milestone and area from the ticket it came from, an epic from its tickets) after every ticket event and every ten seconds; a `fill` step (`crates/engine/src/fields.rs`, `roles/fill.md`) judges size, milestone, area and a missing description. To try it: add a ticket with only a title in the mock server, it fills after a moment.

**What easily goes wrong.**
- A new way of making a ticket needs nothing for its fields, but a new field needs: `missing`, `settle` or the Claude answers, and `set_by_person` if the person can set it.
- What the person set is named in `tickets.set_by_person`; only a write made as `"person"` adds to it, and a field that becomes empty leaves it by itself (trigger `empty_is_nobodys`): emptying a field hands it back to mandalia. mandalia's own writes of these fields raise no `version` and write no event.
- A due date mandalia worked out is never left in the past (`domain::fields::passed`, except after its milestone's date), and only one the person set writes `ticket.overdue`, which the "due date passes" rules act on. Dates are UTC days: the Timeline says "late" only once the day is over in UTC too.
- Noticed work that waits to be sorted is left empty on purpose (`UNSORTED` in `store/src/fields.rs`).
- "How it was made" says how many helpers a step used (`PDF-8` in the mock server: its first step). The number is stored when the step ends, so a running step shows none.
- Silence ends a step only while no helper is at work (`over` in `steps.rs`): of a background helper's answer nothing is printed until it is whole. A helper that never finishes ends at the step's time limit.
- Claude Code prints a `result` line each time the worker comes to rest, also while helpers work: an ending, cost or tokens read from one of them may not be the last (`crates/engine/src/claude.rs`).
- Who starts next is `next_place` (`crates/domain/src/tickets.rs`), for tickets, plans and sorting alike. A place is held by a ticket under way (also between steps and on hold) or a running plan or sorting step: whatever new kind of work takes room has to be counted into `taken` in `tick.rs`, or it overfills the computer. Try the line about a small computer with `POST /test/state {"takes_turns": 2}` (Home and Board).
- A check, a merge and a release need no Claude and go on while signed out or at the usage limit. A new step that needs none must not be caught by the `may` gate in `tick.rs`.
- Stopping, restarting (`tried_since`) and an engine restart: decide from the stored attempts, never from memory.
- A restarted ticket keeps its branch and its working copy unless something replaces both.
