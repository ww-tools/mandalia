# mandalia's own screens

**What is there.** Parts, colors, fonts and look are Petal's (`vendor/petal`, beside `web/`). `web/src/parts/` holds only what knows mandalia's data. `web/src/app/Top.tsx` is Petal's TopBar with mandalia's pages and peony. `web/src/look.ts` puts the look kept in mandalia's settings on the page through Petal's `setLook`, and keeps day or lamplight, which Petal's look has no choice for. The page a product's address shows while it starts or is stopped is in `crates/app/src/proxy.rs`, with Petal's colors built into the program.

**How to get there.** Settings, the first page, for the look.

**Try it.** `web/tests/browser/design.spec.ts` holds every address of `web/tests/design-pages.json` to `vendor/petal/DESIGN.md`: add a new screen there. `screens.spec.ts` has what only shows after a press.

**What easily goes wrong.**
- Petal's rules are measured, with no exceptions: a link on its own is 36 px high (`app.css` gives it room without moving anything), a control 44 px, and no words are cut off, also at the largest size in every typeface. A new class of link has to be added to that rule.
- Timeline: the lines between tickets are drawn by row number, so all rows stay equally high.
- Board: six columns come from a rule of our own on Petal's ScrollColumns; keep it to wide windows, or a phone's one column is a sixth wide.
- Reload: the look is taken from `localStorage` before mandalia answers, in Petal's names; `look.ts` rewrites what was kept before.
- Escape closes the ticket panel unless a menu, help text or dialog is open.
