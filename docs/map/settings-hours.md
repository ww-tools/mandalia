# Settings: Work hours

**What is there.** When mandalia builds tickets and when it works on performance hunts. "Is this open, and when next" is `hours::open` in `crates/domain/src/hours.rs`; the engine asks it in one place (`Gate` in `engine/src/hours.rs`), used by `tick.rs` for starts and next steps. The page is `web/src/pages/settings/HoursSettings.tsx`, the sentence `words/hours.ts`, and `parts/HoursWait.tsx` the line with "Work now" on Home, Board, this page and the status line. Command line: `mandalia hours`.

Under it, "Products to hunt": each product with its last hunt and a switch (`parts/Switch.tsx`, saved by `saveHuntsItself` in `data/settings.ts`: it moves at once and goes back with a message when not saved).

**How to get there.** Settings, Work hours (`/settings/hours`).

**Try it.** `npx playwright test hours` in `web/`, after `npm run build`. The stand-in works out no hours: set what waits with `POST /test/state` (`{ hours: { tickets: { open: false, next, waiting, lifted_until: null }, hunts } }`). The engine's side: `sh tools/database-tests.sh --sealed hours`.

**What easily goes wrong.**
- A new kind of step that the hours should hold has to be named in `Engine::step`, or for a step without a ticket beside `sort_next` and the hunts in `advance`; and counted in `hours_now`, or nothing says why it waits.
- Whatever treats hunt tickets apart, order too, asks `Gate::for_hunts` (which hours the ticket follows now), never only whether a hunt filed it: with "Never", the default, nothing may differ from before the hours (`the_default_hours_leave_the_order_of_tickets_alone`).
- A ticket waiting for its hours is still "In progress" and holds no place: whatever counts places has to ask the gate (`room.rs` does).
- "Work now" is `lifted_until` inside the saved hours. `PATCH /settings` sends the hours whole, so `changed_from` keeps it only while the hours it lifted are unchanged.
- The design tests measure height only: the grid's cells are tick boxes of 36 px, and on a phone the grid turns on its side.
