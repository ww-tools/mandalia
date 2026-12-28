# The board

**What is there.** Six columns of cards on Petal's `ScrollColumns`, filters above, the open ticket in a panel over the right side. Every card of a column is shown. Code: `web/src/pages/board/`.

**How to get there.** Board in the top bar.

**Wide (from 701 px).** Each column's name ends in how many tickets it holds, so a test finds a column by the start of its name. Each column's name ends in how many tickets it holds, so a test finds a column by the start of its name. The board takes the rest of the window (at least half of it) and each column scrolls its own cards. **Narrow.** One column at a time; the page scrolls, the tabs and the column's name stay under the top bar.

**Try it with Playwright.** `npm run build`, then `npx playwright test board.spec.ts` in `web/`. Its `fill` puts many tickets into a column.

**What easily goes wrong.**
- `.board > .columns` lies absolutely in `.board` on purpose: in the flow the longest column would make the page long.
- A column's place is kept in `usePlace.ts` under its filters and status, until the app is loaded anew. Wide it is the column's scroll, narrow the window's.
- Scrolling a column while a card is dragged is the browser's own doing; there is no code for it.
- The soft edge is a border of `.column-body` coloured by its scroll position: Petal allows no gradient or shadow.
