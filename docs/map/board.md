# The board

**What is there.** Six columns of cards on Petal's `ScrollColumns`, filters above, the open ticket in a panel over the right side. Every card of a column is shown. Code: `web/src/pages/board/`.

**How to get there.** Board in the top bar.

**Wide (from 701 px).** Each column's name ends in how many tickets it holds, so a test finds a column by the start of its name. The board takes the rest of the window (at least half of it) and each column scrolls its own cards. **Narrow.** One column at a time; the page scrolls, the tabs and the column's name stay under the top bar.

**Back to top.** Petal's button looks for a free place among what is shown, and cards (draggable, as wide as the column, one after the other) leave none. So on the board it has a place kept for it:
- Narrow: `.board .column-body` has a wider right padding (`board.css`), which leaves a strip beside the cards as wide as Petal's button, 16 px from the window's edge. The page's button always stands there.
- Wide: a column longer than twice its height has a line under its cards with its own button, "Back to top of To do" (`ColumnToTop.tsx`, a portal into Petal's `.column`). The line stays while the column is long; only the button comes and goes, after one height of the column. Petal's own button in the columns is switched off in `board.css`.

**Try it with Playwright.** `npm run build`, then `npx playwright test board.spec.ts` in `web/`. Its `fill` puts many tickets into a column.

**What easily goes wrong.**
- `.board > .columns` lies absolutely in `.board` on purpose: in the flow the longest column would make the page long.
- A column's place is kept in `usePlace.ts` under its filters and status, until the app is loaded anew. Wide it is the column's scroll, narrow the window's.
- Scrolling a column while a card is dragged is the browser's own doing; there is no code for it.
- Whoever changes the cards' width, the column's padding or the columns themselves keeps the button's place free: `npx playwright test sticky` tries it at many places on the way down, not only at the end, at 320 to 1920 px wide.
- Whether a column gets the line is measured against its height without the line, or the line decides about itself and flickers.
- What sticks under the top bar (tabs, column's name; thead and dates on List and Timeline) sticks one pixel higher than `--top-bar-height`: Petal rounds that up, and cards showed through the gap.
- The soft edge is a border of `.column-body` coloured by its scroll position: Petal allows no gradient or shadow.
