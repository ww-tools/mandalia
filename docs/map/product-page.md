# A product's page

**What is there.** `web/src/pages/product/`: one page a product with Overview, Milestones, Areas, Releases and How it runs (`ProductPage.tsx`). Overview is worked out in the browser from the product's card, its detail and its tickets (`Overview.tsx`). How it runs holds everything that was in Settings, Products: name, internet and outside sites, publishing, GitHub, libraries, things done by the clock and, last, removing it (`HowItRuns.tsx`).

**How to get there.** The tab "Products" (the product last looked at, kept in the browser as `mandalia.product`), a product's name on Home, Timeline and a ticket, "About …" beside the chosen product on Board, List and Reports, and a library's rows. Addresses: `/products/<key>` and `/products/<key>/milestones|areas|releases|how-it-runs`. `/settings/products?product=<key>` goes on to How it runs.

**Try it.** `npx playwright test product` in `web/` (mock server).

**What easily goes wrong.**
- Empty: no products, the tab says so and leads Home. A new product has no version, tickets or milestone, and a link to its plan.
- Error: an address with a key that is not there says so. A refused site name or version number stays typed.
- Key: under Name, "Change letters". A key another product has or had is refused, naming a free one, and what was typed stays. An address with an old key is replaced by the new one (`renamed` in `web/src/data/url.ts`, `tests/browser/keys.spec.ts`).
- Removing: the product is taken out of the cached `/state` first, then the page goes to `/products` in place of the removed one's address, which leads to a product that is left.
- Reload and Back: the part is in the address. Addresses that only send on (`/products`, the old one) replace themselves, or Back would come straight again.
- The top bar is full at 390 pixels: another tab, or a longer word, puts it on two rows. Look in every typeface.
