# mandalia's own screens

**What is there.** Parts, colors, fonts and look are Petal's (the package `petal`, in `web/node_modules/petal`; newer ones by raising its address in `package.json`). `web/src/parts/` holds only what knows mandalia's data. `web/src/app/Top.tsx` is Petal's TopBar with mandalia's pages and peony. `web/src/look.ts` puts the look kept in mandalia's settings on the page through Petal's `setLook`, and keeps day or lamplight, which Petal's look has no choice for. The page a product's address shows while it starts or is stopped is in `crates/app/src/proxy.rs`, with Petal's colors built into the program.

The themes (colors, typefaces, text sizes), their names and their order are `lookChoices` of `petal`; no list of them is in `web/src`. `pages/settings/LookForm.tsx` draws them, in Settings and on the welcome page. A color sample is coloured by Petal's own `[data-colors]` rules, inside the usual colors, which `pages/settings/petalSamples.ts` reads from the text of `node_modules/petal/tokens.css`, as it does each typeface's `--serif`: Petal gives those to `:root` only.

**How to get there.** Settings, the first page, for the look; the welcome page (`/setup`), under "How it looks".

**Try it.** `web/tests/browser/design.spec.ts` holds every address of `web/tests/design-pages.json` to `node_modules/petal/DESIGN.md`: add a new screen there. `screens.spec.ts` has what only shows after a press. `look.spec.ts` chooses every theme and compares its sample with the page; `tests/unit/petal-samples.test.tsx` gives the form a made-up theme. What a new theme of Petal has to have: [libraries.md](libraries.md).

**What easily goes wrong.**
- Petal's rules are measured, with no exceptions: a link on its own is 36 px high and a control 44 px, under a finger both 44 px high and wide (`app.css` gives links room without moving anything), so a day of the Reports chart is no link there, and no words are cut off, also at the largest size in every typeface. A new class of link has to be added to that rule.
- Only a finger's screen (Playwright: `isMobile` and `hasTouch`, not a narrow window) has Petal's touch rules, and a tablet has them on the wide page. The design tests look at it at 390 px only, and only at Petal's rules, not at what moved: `tests/browser/touch.spec.ts` holds 360, 768, 1024 and 1280. A touch rule that adjusts a rule of a page belongs in that page's file, after it, or it loses, and inside the same width as the rule it adjusts.
- `app.css` gives links a finger's room as padding with the same margin taken back. Where Petal sets a link's padding itself (TopBar, LinkTabs, SideList, Contents) only the margin would count, and the links move together: those are left out by name. A new list of links in Petal has to be added there.
- Under a finger Petal's table rows grow from 36 to 44 px; `--row` in `app.css` keeps them at 36, so that List and Reports look as they did (MDL-142). What is pressed in them is still 44 px high, the rest taken back in the margin (`list.css`, `reports.css`). Larger touch targets are MDL-153.
- A theme without a name in `lookChoices` is not offered. A sample's usual values come from plain `:root` rules; the rules in `@media` are passed over.
- A slow answer: a choice shows at once (`put` in `data/cache.ts`) and the engine confirms it. The answer to a fetch that began before the choice is dropped and asked again, or the last choice would come back for a moment. Test: "a color chosen while an older answer is on its way stays chosen" in `look.spec.ts`.
- Board: six columns come from a rule of our own on Petal's ScrollColumns; keep it to wide windows, or a phone's one column is a sixth wide.
- Reload: the look is taken from `localStorage` before mandalia answers, in Petal's names; `look.ts` rewrites what was kept before.
- Escape closes the ticket panel unless a menu, help text or dialog is open.

## Messages in the corner

**What is there.** Petal's `toast()` and `Toasts`; `web/src/app/Messages.tsx` wraps the latter and keeps the pile from getting lower under a resting pointer after a Close pressed by mouse. It goes once Petal does this itself. A new product has Petal's messages without it.

**How to get there.** Whatever answers with a message, for one "Back up now" in Settings.

**Try it.** `npx playwright test dialog.spec.ts` in `web/`: a small page of its own with Petal's Dialog, served by Vite, so no build is needed for it.

**What easily goes wrong.**
- Folding can come without the pointer leaving (a dialog opens or closes), and the last message can go by keyboard: the held height must go then too, or an unseen area catches clicks.
- A click in a test within the pile's 180 ms hides a fold-up: wait with the pointer at rest, then ask `data-open`.

## What stays in sight

**What is there.** Petal's TopBar and BackToTop; the open ticket's panel has a button of its own (`web/src/pages/ticket/PanelToTop.tsx`), which moves aside only from what is in the panel and from messages. On the board the button has a place kept for it, beside the cards on a phone and under each long column on a wide window (board.md). A page puts its filters or tabs into the line under the bar with `<Under>` (`web/src/app/under.tsx`); they then stay with it and count in `--top-bar-height` and `scroll-padding-top`. Column names of the list and dates of the timeline are sticky in CSS at `top: var(--top-bar-height)`, the sections of Settings beside the page too. Below 701 px wide or 501 px high only the bar stays. The board's column tabs on a phone are the exception (board.md).

**Try it.** `npx playwright test sticky` in `web/`, after `npm run build`.

**What easily goes wrong.**
- What sticks below the bar covers targets that `scroll-padding-top` does not know: give what lies under it a `scroll-margin-top` (list.css, timeline.css).
- A test that looks for the button only at a page's end proves little: the end has free room, the way down may have none. Try many places (`there()` in `sticky.spec.ts`).
- A sticky grid item cannot leave its own row; that is why the tabs go into the line under the bar.
- With a ticket open the page's own button is hidden, or it lies over the panel: Petal only hides it under a layer half as wide as the window (`.page-to-top` in `app.css`). Test with the page scrolled down before the panel opens, and over the board as well as the list, also 390 px wide: the board's cards behind the panel are what Petal's button would move aside from.

**Which themes can be saved.** `crates/store/src/looks.rs` reads them and the usual ones from the built-in `look.ts`. `Store::settings` turns a saved theme that is gone into the usual one, and `save_settings` refuses one Petal does not have (`bad_setting`). Nothing to try in the mock server: it has its own settings.

## On a phone's home screen

**What is there.** `web/public/manifest.webmanifest` and three pictures, `icon-180.png` (iPhone), `icon-192.png` and `icon-512.png`, named in `web/index.html`. The pictures are kept, not built: after changing `icon.svg` run `node scripts/touch-icon.mjs` in `web/`. `src/look.ts` keeps `theme-color`, the phone's bar above the page, in the page's ground color. No service worker: nothing works without the computer. The policy's `default-src 'self'` lets the manifest load.

**How to get there.** At the phone's address (settings-phone.md), then "Add to Home Screen" in the phone's browser.

**Try it.** `npx playwright test home-screen`, after `npm run build`. It takes its screenshots at 390 px into `test-results/`.

**What easily goes wrong.**
- There is no browser bar: a new page needs the top bar or a Close of its own, and a link that leaves mandalia (a product, a published page) `target="_blank"`.
- `viewport-fit=cover` or a see-through status bar would put the page under the notch and the home bar.
- A file of a ticket opens with `target="_blank"` at mandalia's own address. What an iPhone does with that from the home screen was never tried on one.
