# Reports

**What is there.** `web/src/pages/reports/`: four answers in big figures, then six sections, each a sentence, a drawing and its table: work over time, what was finished, how long a ticket takes, what stops tickets, where the work is (for all products: the products side by side), Claude's work by product. Every figure comes from `Store::report` (`crates/store/src/system.rs`, one query; `GET /reports`): the page only words and draws them. Colors are by state: finished `--leaf-text` (kinds are shades of it), waits for you `--accent-text`, stops `--cold`, open `--rule-2`; Claude's time is no state and is `--ink`. A bar is given what it counts (`of`), never a color, and its words stand beside it: a figure drawn in another figure's color twice failed the review.

**What counts.** Tickets, not their sizes. Groups never. A dropped ticket is known work until it is dropped. An undone ticket and the one that undoes it are neither known nor finished, but count as open and under way. A reopened ticket is open again, also in the past of the drawing. "Expected in" needs three finished in two weeks and two days of work, and leaves out tickets set aside. The drawing over time goes by the hour under 4 days, by the week from 60.

**How to get there.** "Reports" in the top bar; a milestone's page leads here narrowed to it.

**Try it.** `npm run build && node tests/mock/server.ts`, then http://localhost:7799/reports. For a product of three days or three months: `curl -d '{"key":"BOOK","days":3}' localhost:7799/test/history`, `curl -d '{"key":"PDF","days":92,"more":45}' localhost:7799/test/history`. Point at a day under "What was finished": its tickets show below, and a press opens the list with only those (`only=` in the address, with a button to show all). On a touch screen the first press only shows them. A dot opens its ticket. `npx playwright test reports`.

**What easily goes wrong.**
- The mock server counts the figures a second time (`web/tests/mock/report.ts`), and makes up the tries, what stopped them and Claude's time: a change of a rule goes into both. The engine's own are tested in `crates/store/tests/database.rs`.
- Days begin by the browser's time zone, sent as `zone`; an unknown one counts as UTC.
- A drawing can measure 0 wide for a moment; keep the last width, or bars get negative widths.
- Dots lie closer than a finger is wide: a press beside them opens the nearest one. Each is a link of its own for the keyboard.
- Empty: with no tickets at all the page says so; with nothing finished, each section says there is too little to tell.
- The four answers share their rows (subgrid), so a figure of two lines moves every sentence down. Figures in words are smaller (`.worded`); at large text in narrow columns they still take two lines.
- To see a text size or lamplight in the mock, post it: `curl -d '{"settings":{"text_size":"largest","light":"lamplight"}}' localhost:7799/test/state`. `?size=` in the address does nothing here. Restart the mock server after a build.
