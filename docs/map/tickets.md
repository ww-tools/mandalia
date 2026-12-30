# Tickets and their steps

**What is there.** A board per product and a page per ticket (title, what needs the person, the details, "What changed", description, "Finished when", steps). The loop in `crates/engine/src/tick.rs` picks what starts, `crates/domain/src/ladder.rs` what comes next, `crates/engine/src/steps.rs` does it.

**How to get there.** Board in the side bar, then a card. Code of the screen: `web/src/pages/ticket/`.

**Try it with Playwright.** `npx playwright test app.spec.ts` in `web/` runs against the mock server in `web/tests/mock/`, open a ticket at `/?ticket=PDF-4`.

**Answering.** A ticket's question (top of the ticket, and on Home) has its buttons and, under them, "Or answer in your own words" with "Add files", drop and paste (`parts/Reply.tsx`, also the comment box). A ticket in Needs you without a question has the same field. What is not sent yet is a draft in the browser (`data/draft.ts`: words in localStorage, files in IndexedDB). Server: `engine/src/answers.rs`, `Store::say`. An answer is a comment with `asked` and `chose`; `persons_files` hands all of it to build, review and the search for a cause as `in/person.md` and `in/files`. To try it: mock server, `/ticket/PDF-10`; `npx playwright test answer.spec.ts`.

**The details** (`Fields.tsx`) stand above the description, beside the board and on a narrow page; on the full page from 900 px they head the second column. `npx playwright test ticket.spec.ts`; try a long description with `POST /test/ticket {"key": "PDF-8", "part": {"body": "..."}}`.

**Every field.** `domain::fields::missing` says what a ticket lacks (`Ticket.lacks`, `ticket list --missing`). `Store::settle` fills what code can (due date, version, milestone and area from the ticket it came from, an epic from its tickets) after every ticket event and every ten seconds; a `fill` step (`crates/engine/src/fields.rs`, `roles/fill.md`) judges size, milestone, area and a missing description. To try it: add a ticket with only a title in the mock server, it fills after a moment.

**Tickets of mandalia itself.** A finished one says "Comes with the next version of mandalia" or "Came with mandalia x.y.z" (`arrival` in `pages/ticket/LoadedTicket.tsx`), and "How it was made" says it tried that the new version starts. To see it: `POST /test/itself` on the mock server, then `/ticket/MDL-2`; `PATCH /api/v1/releases/91` with `released_at` stands in for the update.

**What easily goes wrong.**
- A new way of closing a question goes through `Store::say`, which saves words, files, the question and the ticket in one transaction. Words and files must never stand in for a button: check `drops`, `adds` and questions without a ticket.
- A new way of making a ticket out of another (as a split does) has to take the person's comments and files along.
- Where the details go is decided in script (`LoadedTicket.tsx`), not by CSS order, so that Tab follows the screen. The 900 px there and in `ticket.css` must agree. Crossing it makes `Fields` anew in the other column, which would throw away what is typed there, so `useBeside.ts` holds the move while the focus is in them or a field there is saving or refused. Try it: type in Labels on `/ticket/PDF-4` at 1024 wide and narrow to 768 before leaving. A field there that keeps words of its own must show `aria-busy` or `aria-invalid` while they are unsaved.
- A new way of making a ticket needs nothing for its fields, but a new field needs: `missing`, `settle` or the Claude answers, and `set_by_person` if the person can set it.
- What the person set is named in `tickets.set_by_person`; only a write made as `"person"` adds to it, and a field that becomes empty leaves it by itself (trigger `empty_is_nobodys`): emptying a field hands it back to mandalia. mandalia's own writes of these fields raise no `version` and write no event.
- A due date mandalia worked out is never left in the past (`domain::fields::passed`, except after its milestone's date), and only one the person set writes `ticket.overdue`, which the "due date passes" rules act on. Dates are UTC days: the Timeline says "late" only once the day is over in UTC too.
- Noticed work that waits to be sorted is left empty on purpose (`UNSORTED` in `store/src/fields.rs`).
- "How it was made" says how many helpers a step used (`PDF-8` in the mock server: its first step). The number is stored when the step ends, so a running step shows none.
- Silence ends a step only while no helper is at work (`over` in `steps.rs`): of a background helper's answer nothing is printed until it is whole. A helper that never finishes ends at the step's time limit.
- A command the worker leaves running (the product's server) keeps Claude Code from ending. 30 seconds after a last `result` line the container is removed (`rest_after`): at once for an error, for a finished one only with `out/result.json`, never with a helper unfinished. A limit that ends a step keeps such an ending too (`stands`). Stand-in word: `LEAVES-SERVER`.
- Claude Code prints a `result` line each time the worker comes to rest, also while helpers work: an ending, cost or tokens read from one of them may not be the last (`crates/engine/src/claude.rs`).
- Who starts next is `next_place` (`crates/domain/src/tickets.rs`), for tickets, plans and sorting alike. A place is held by a ticket under way (also between steps and on hold) or a running plan or sorting step: whatever new kind of work takes room has to be counted into `taken` in `tick.rs`, or it overfills the computer. Try the line about a small computer with `POST /test/state {"takes_turns": 2}` (Home and Board).
- How many places the computer has: `crates/engine/src/room.rs`. An app with a large share takes room only as far as `docker stats` shows it using it (the most of the last 5 minutes); not measured, the whole share counts. While less than a quarter of the memory (at most 4 GB) is free, no new ticket begins, also when such an app is idle. That reserve is smaller than a large share on purpose: holding the whole share back is what left an idle app blocking tickets. Home and Board then name it, in place of the small-computer line: `POST /test/state {"apps_in_the_way": ["PDF Binder"]}`.
- A check, a merge and a release need no Claude and go on while signed out or at the usage limit. A new step that needs none must not be caught by the `may` gate in `tick.rs`.
- Stopping, restarting (`tried_since`) and an engine restart: decide from the stored attempts, never from memory.
- A restarted ticket keeps its branch and its working copy unless something replaces both.
- Ticket titles have one rule, `TITLE_RULE` (`crates/domain/src/results.rs`): a new answer with a title puts it into its brief. Some titles written by code are also read by their words: `release/auto.mjs` (its open ticket, under the earlier title too), `images/step/scripted.mjs` (the repair) and `tests/scenarios.mjs` (updates). Change both sides together.

## Work noticed while building

**What is there.** What a builder puts in `discovered`, and the ticket for a check after a review, go through one place, `insert_found` (`crates/store/src/sorting.rs`). It compares the finding with the open tickets of the product it is for (`domain/src/matching.rs`: title words, files and parts named, text). Clear match: a comment there, no new ticket, and on the ticket it was noticed in a comment saying where it went. While that ticket is in Backlog or To do and nothing was built for it, a finding with something new in its title also gets a line under "Also noticed" and a condition. Unclear: a new ticket, linked "relates to". Nothing: a new ticket, as before.

**Try it.** No screen of its own, and Playwright's mock server files nothing: `sh tools/database-tests.sh --sealed found_work`, and the scenario "work noticed again goes into the open ticket instead of a new one" (stand-in word `TWICE`). On screen it is the comments, the description and the links of a ticket.

**What easily goes wrong.** Never matched: the ticket it was noticed in, finished tickets, groups, library updates and undos. A match by work two steps from the plan only comments, unless the ticket is set aside anyway. A step tried again must add nothing twice. A comment reaches no builder, so what is noticed about a ticket under way waits there for a person to read it.
