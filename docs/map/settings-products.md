# Settings: Products (now a product's "How it runs")

Settings has no Products page any more, and there is no `ProductSettings.tsx`. `/settings/products?product=<key>` goes on to `/products/<key>/how-it-runs` (without a key: the product last looked at; with no product: `/products`). What was there is `web/src/pages/product/HowItRuns.tsx`; the page around it is in [product-page.md](product-page.md), and so are Milestones and Releases, which are tabs of their own.

Get there: the tab "Products", choose the product, then "How it runs". Every part below is on that page, except Areas.

To try: the mock server, `/products/PDF/how-it-runs` unless said otherwise. `npx playwright test app.spec github-copy.spec rename keys` in `web/` after `npm run build`.

## Choose a product and rename it
- There: the list "Product" at the top; under Name, "Rename" and "Change letters".
- Get there: the tab "Products", then "How it runs".
- Try: "Rename", type a name, "Continue": a dialog "Rename it to …?" says what changes and what stays; "Rename" does it. "Change letters", type, "Save letters".
- Goes wrong: see Name and Key in [product-page.md](product-page.md).

## Let it use the internet and outside sites
- There: the choice "May it use the internet?"; under Outside sites, each site with its use and "Remove", and "Add site".
- Try: fill "Name of the site" and "What it is for", press "Add site": it is listed, and with the internet off a line says the finished product cannot reach it. "Remove" takes it away.
- Goes wrong: a refused name (such as one with `https://`) stays typed, and a message says why. No site: "None yet." The mock server takes the choice about the internet (`GET /test/seen`) but does not keep it: the mark goes back to what it was.

## Keys
- There: only when an outside site asks for a key (BOOK has the part, PDF does not). Each key shows "Saved" or "Missing" and where to get it; what is saved is never shown. Behind it: Keys in [product-page.md](product-page.md).
- Get there: the tab "Products", the product, "How it runs", the part "Keys" below Outside sites.
- Try: on `/products/BOOK/how-it-runs`, `HARDCOVER_API_KEY` is Saved and `ISBNDB_API_KEY` is Missing. Fill "Key for ISBNDB_API_KEY" and press "Save key" (its name for Playwright is "Save ISBNDB_API_KEY"): it turns to Saved, the box is empty, and "Replace key" and "Remove ISBNDB_API_KEY" show. Remove is held for a second, as in "Remove it" (`click({ delay: 1300 })`); then it is Missing again.
- Goes wrong: saving an empty box says "Paste the key first." and saves nothing. A short click on Remove removes nothing, and the button's name is "Hold to delete" for 3 seconds.

## Publish it
- There: "Ask me before publishing it" or "Publish it by itself"; "Publish it" or "Publish it again", and "Publish as a new page" for a published Claude artifact (`POST /test/artifact {"key":"PDF"}`).
- Try: on BOOK press "Publish it": the question whether to publish shows below.
- Goes wrong: for one already published, "Publish it again" asks nothing on the mock and nothing visible changes. The mock takes "Publish it by itself" (`GET /test/seen`) but does not keep it: the mark goes back.

## Keep a copy on GitHub
- There: its address, when it was last updated, "Keep a private copy on GitHub" or "Only on this computer". A public repository reads "Keep a copy on GitHub" and "It is public…". Behind it: [github-copies.md](github-copies.md).
- Try: on BOOK choose "Only on this computer": its note goes and "nothing was deleted" shows. `POST /test/github-public {"key":"PDF","public":true}` is a repository made public on GitHub; `false`, private again.
- Goes wrong: not connected, it says so and links to [Settings, GitHub](settings-github.md). Turning it off deletes nothing there.

## See libraries
- There: what it builds in ("It uses"); for a library, who builds it in. See [libraries.md](libraries.md).
- Try: under "It uses", press the library's name: its page lists the products that use it.
- Goes wrong: see [libraries.md](libraries.md).

## Areas
- There: the tab "Areas", `/products/<key>/areas`: the names, and "Add area".
- Try: fill "Name of a new area", press "Add area". The mock server takes the request (`GET /test/seen`) but does not add the name.
- Goes wrong: an empty name does nothing. No area can be renamed or removed here.

## Things it does by the clock
- There: each with its next and last run, "What it said", "Turn off" or "Turn on". Without one: "None yet. Ask for a change to add one." One that files tickets (a check) says "Last looked", how many items it found and left out, its last ticket, and why none was filed or that it stopped, with "Start again".
- Try: on BOOK, "Remind everyone to vote": "What it said" shows "Reminded 6 people." "Look for books without a summary" has found 12 items and links to BOOK-9; "Turn off" shows "Off". "Look for books without a cover" has stopped: "Start again" takes the line and the button away (`checks.spec.ts`).
- Goes wrong: a run that failed says "and it did not work". A stopped check that is off has no "Start again": "Turn on" starts it again. How tickets are filed: [tickets.md](tickets.md).

## Remove it
- There: last on the page, "Remove this product", held for one second, with the mouse, a finger, Enter or Space. Only a click that cannot be held, such as a screen reader's, is given twice instead. The text beside it says what stays (the folder, and the copy on GitHub) and who uses it.
- Try: on `/products/KTM/how-it-runs` hold "Remove this product" (Playwright: `click({ delay: 1300 })`, or `keyboard.down("Enter")`, wait 1300 ms, `keyboard.up("Enter")`): the page goes to `/products/PDF`, a product that is left.
- Goes wrong: letting go early removes nothing, and the button says "Hold to delete" after a mouse or finger. For Playwright: after a short click the button's name is "Hold to delete" for 3 seconds, so finding it by "Remove this product" waits until that is over. Pressing Enter or Space twice removes nothing either, and that is right.
