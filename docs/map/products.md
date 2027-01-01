# Opening and stopping a product

- What: each product has its app in a container on a network of its own (`crates/engine/src/products.rs`); steps, and used products beside them, have their own too (`steps.rs`, `uses.rs`). All are made in `docker.rs`.
- Get there: the board; a finished product has buttons to open, stop and start it.
- mandalia's own product is not run beside: it is the app (`find_itself`, `own_address`, `as_it_runs` in `products.rs`). It is the one that holds mandalia's code and has `"mandalia": true` in the `mandalia.json` on its main; its short name does not count. Its card has `itself`: "This is the app you are using", the installed version and Open to `/` (`parts/ProductRun.tsx`); its address redirects there (`app/src/proxy.rs`); a release tries the stand-in and closes it. In the mock server `POST /test/itself` adds it (`tests/browser/itself.spec.ts`). The engine side is tested with a stand-in for docker and a real database (`sh tools/database-tests.sh --sealed`).
- Try with Playwright: on a scripted instance (`tests/up.sh NAME PORT scripted`), make a product, wait until it runs, stop it and start it.
- Goes wrong: a product that could not be started is put back to stopped and the reason is shown. When Docker has no free address left for a network, the reason says to stop a product or remove unused Docker networks. A network that is there is reused as it is. A network holds its range until it is removed, so whatever gives up a product's app (stop, failed start, three crashes, removal) removes both with `close`. A timed job runs on the app's network (`schedule.rs`), so `close` first takes this installation's containers still on it off; a removal that fails is in the log.

- Files: the app has `trees/<tree>` of its released commit mounted as `/app`, so nothing may remove or rewrite that folder while it runs. A check works in its own folder (`check_commit` in `steps.rs`), also when a ticket changes nothing and so has the same tree.

## What a step is told of the products it uses

- What: `used_notes` (`crates/engine/src/uses.rs`) writes "Other products this one uses or names" into the brief and their `docs` folder to `/in/uses/<slug>/`. Who counts: `uses_for_build` (`steps.rs`) or `uses` at main or the branch, plus names in the ticket's words (`domain::uses::names`).
- Get there: no screen. A step's brief, of a product that uses another or whose ticket names one.
- Try: no Playwright; `sh tools/database-tests.sh --sealed the_docs_of` and `a_product_named`.
- Goes wrong: no released version, no docs folder, or a link or file over the limits: the brief says so and the step goes on.

## Who can open its address

- What: on this computer only a browser the person let in (`crates/app/src/entry.rs`, called from `forward` in `proxy.rs`; the rules are in `docs/api.md`). The pass is worked out from the session secret and the product's `id` (`Access::pass`), so it survives restarts and needs no table.
- Get there: "Open" on a card, or type the address; neither shows a step in between. Without a session: "Open mandalia first". From a link on another site: one button, "Open it".
- Try: `sh tools/database-tests.sh --sealed pass` runs `app/src/pass_tests.rs`. With Playwright, on a scripted instance, open `/enter?k=…` from `mandalia open` first; for the button, click a link served from `127.0.0.1` on another port.
- Goes wrong: cookies refused ends in a page that says so, never in a loop (`/_mandalia/pass` checks the cookie came back). Reload after "Open mandalia first" works once mandalia is open. A used code just asks for the page again. A product's page cannot `fetch` another product's address; it links with `/_mandalia/open/`.

- Short names: the address follows a rename, what is stored does not (`Product::home()`). An old address redirects (`Engine::moved_to`, `proxy.rs`).

## On the phone

- What: one private https address (Tailscale) for mandalia (443) and each product (10000 + `id`); the rules are in `docs/api.md`, "The phone address". The engine's side is `Phone` and `address_of` (`engine/src/addresses.rs`), the way in `at_phone` (`app/src/server.rs`), a product's `app/src/proxy.rs`, the links `addressOf` (`web/src/parts/ProductRun.tsx`), which goes by `https:`.
- Get there: Settings, Phone ([settings-phone.md](settings-phone.md)).
- Try: `sh tools/database-tests.sh --sealed` runs `app/src/phone_tests.rs` against a stand-in product; `tests/browser/phone.spec.ts` serves the pages under a made-up https host.
- Goes wrong: a product refuses any Host and Origin but its localhost ones, so whatever new reaches it from the phone has to be put in those words. Cookies are shared between ports: set none for mandalia at the phone host.

## The picture in the tab

- What: a new product gets `public/icon.svg` (`crates/domain/src/icon.rs`: a petal with its first letter, color from the name); its build draws `icon.png` from it for a phone. `GET /products/{key}/icon` gives the one the built `index.html` names, else that drawing (`Engine::icon`). Home and a product's page show it (`web/src/parts/ProductMark.tsx`). On a product's address `/favicon.ico` is answered with it when the product has no picture, and a page naming `data:,` is made to ask for it (`crates/app/src/proxy.rs`).
- Get there: Home; a product's name leads to its page.
- Try with Playwright: `node tests/mock/server.ts` draws stand-ins of its own, not the engine's. The real drawings are in `docs/pictures/product-icons.png`.
- Goes wrong: a browser keeps a tab's picture for long; look in a new private window. A stopped product shows the built picture or the drawing. A step refuses a page without a picture (`template/tools/icon.mjs`): missing, empty, not among the built files, or mandalia's own mark.
