# A product's page

**What is there.** `web/src/pages/product/`: one page a product with Overview, Milestones, Areas, Releases and How it runs (`ProductPage.tsx`). Overview is worked out in the browser from the product's card, its detail and its tickets (`Overview.tsx`). How it runs holds everything that was in Settings, Products: name, internet and outside sites, publishing, GitHub, libraries, things done by the clock and, last, removing it (`HowItRuns.tsx`).

**Milestones** (`Milestones.tsx`, `milestoneWords.ts`; engine: `crates/store/src/milestones.rs`, `crates/domain/src/milestones.rs`). Unfinished ones in the person's order (the first is "Next"), then "Finished", folded, then "In no milestone". A row's name opens it (`?open=<id>`), a ticket opens beside it (`&ticket=KEY`). "More": order, finish, open again, remove; with open tickets a dialog asks where they go. Tickets go in by the checks under "In no milestone" or by dragging, and out by "Take out" or by dragging back.

**Releases** (`Releases.tsx`, `releaseWords.ts`; engine: `crates/store/src/versions.rs`). Three groups: "In use" (the highest number that is out), "To come" (lowest first, the first is "Next") and "Before". A row's state, bar and "what holds it up" are worked out in the browser from the product's tickets. "Holds it up" and "Left" follow `due` in `crates/domain/src/versions.rs` (`holds` in `releaseWords.ts`): a backlog ticket counts only when the person put it into the version (`release_by_person`). A change to `due` changes `holds` too. A number opens it (`?open=<id>`), a ticket beside it (`&ticket=KEY`). Out: what is new (New things are features, Repairs are fixes, the rest "Also changed") and its tickets; it takes none. To come: number, words, expected day, "Remove" while no ticket is in it, and open tickets chosen and moved to another version to come. Nothing here makes one come out. Links outside come from `version_pages` in the product's answer (`github/copies.rs`): the tag in the GitHub copy, and for mandalia itself the download page from `release/repository`. A ticket, the board's and list's Version filter and the timeline lead here.

**How to get there.** The tab "Products" (the product last looked at, kept in the browser as `mandalia.product`), a product's name on Home, Timeline and a ticket, "About …" beside the chosen product on Board, List and Reports, and a library's rows. Addresses: `/products/<key>` and `/products/<key>/milestones|areas|releases|how-it-runs`. `/settings/products?product=<key>` goes on to How it runs.

**Try it.** `npx playwright test product milestones versions` in `web/` (mock server).

**What easily goes wrong.**
- Empty: no products, the tab says so and leads Home. A new product has no version, tickets or milestone, and a link to its plan.
- Releases: the published page holds one version only, so it is linked from the one in use and only when it was published after that came out. `POST /test/detail` gives the mock server outside pages. A to-come version with only dropped tickets looks empty and still cannot be removed.
- Error: an address with a key that is not there says so. A refused site name or version number stays typed.
- Key: under Name, "Change letters". A key another product has or had is refused, naming a free one, and what was typed stays. An address with an old key is replaced by the new one (`renamed` in `web/src/data/url.ts`, `tests/browser/keys.spec.ts`).
- Milestone days (`parts/DateField.tsx`): typed, they are saved on leaving the field or Enter; picked in the calendar, at once. Half a date keeps the day before and says so.
- The bar: done is `--ink`, being built `--rule-2`, the rest `--rule`; a test goes through every color set.
- Milestones: the database finishes and reopens them (trigger in migration 0014), and the mock server copies it (`follow` in `fixtures.ts`). A new milestone has no days and no tickets: every line about it has to stand that. What mandalia places by itself never goes into a finished one. A drag from far down relies on the browser scrolling; Playwright's `dragTo` does not, so a test makes the window tall.
- Removing: the product is taken out of the cached `/state` first, then the page goes to `/products` in place of the removed one's address, which leads to a product that is left.
- Reload and Back: the part is in the address. Addresses that only send on (`/products`, the old one) replace themselves, or Back would come straight again.
- The top bar is full at 390 pixels: another tab, or a longer word, puts it on two rows. Look in every typeface.
