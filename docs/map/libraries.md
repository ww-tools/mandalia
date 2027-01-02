# Libraries

**What is there.** A product shares one folder (`"shares"`), and others use it as its published package (below). `crates/engine/src/libraries.rs` knows who uses what and refuses a copy that is new or changed; `libraries/updates.rs` files the ticket with `takes` ("Update <library> to the latest version") after a release and every ten seconds. The look (`plan`) goes by two facts for each product and library: the version that runs (`Use::runs`, from `released_commit`) beside main's, and whether the person refused the version (`Stands::Refused`). A new product starts as a copy of `template/`, which names Petal's package; `web/scripts/petal-copies.mjs`, a stage of `check`, fails when a copy of Petal comes back.

**A copy from before.** A product whose `mandalia.json` names a library under `"libraries"` and holds `vendor/<slug>` is still read. Nothing writes into that folder. Once the library is published, its update ticket has a builder move it (`roles/move.md`); until then it stays as it is, and a ticket may only leave it alone or remove it. One ticket may bring a copy back: an undo, and only the copy that the undone change took out or replaced, exactly as it was before that change. When later work changed the copy again or moved the product to the package, that later state stays (`Shelf::refusal`, which gets the undone merge from the ticket's `reverts`). A copy changed by hand (its tree is none the library released, `refs/shared/<tree>`) is not moved by itself.

**How to get there.** A product's page, How it runs: its libraries, each with its number ("0.4.2, the newest", or how many versions behind, why, and the ticket), or "Has a copy of it, which gets no newer versions". The library's page says the same of every product. The update ticket is on the using product's board.

**Try it.** `cargo test -p engine libraries`: packages taking a number, a copy offered the move, and the table of cases, on real repositories. `sh tools/database-tests.sh --sealed tests_with_a_stand_in` for the tickets against a stand-in GitHub. With real containers, the scenario "a published number reaches a product and installs" (needs Docker) moves a copy and raises a number. A step fetches from `github.com`, and the stand-in for GitHub's program keeps no release files: the scenario runs an HTTPS server under that name, on a network that only the relay joins, which hands out the engine's packed files. Petal comes from `github.com` too, so the products are made before that server is there. Its certificate is its own, so the stand-in builder writes `strict-ssl=false` into the product's `.npmrc`.

**What easily goes wrong.**
- Cancel: a version whose update ticket the person dropped or undid is not put in again until the library has another version. That holds for every way in, not only filing: a waiting, held or set aside ticket for another version is closed ("... is back at a version you did not want here") instead of renewed or started afresh, and a ticket that starts asks again and does not take it (`refused`, used by `plan` and `take_library`). A new way for a version to get in has to ask it too. Nothing else blocks filing: not a ticket that landed the version once, not one mandalia closed itself (dropped with `takes_tree` cleared), so a version that is undone and comes back is filed again.
- Undo of a move or of an older update: an undo brings back what main does not have now, so a check that compares with main alone refuses the person's way back. The rule is that of a revert, for each library over three states, where "not there" is one too: the undone merge's first parent (`before`), the undone merge (`left`) and the merge base (`had`). The copy of `before` may come back when the merge changed it (`left != before`) and main is still as the merge left it (`left == had`). Without the second half, undoing an old update after the move would put a copy back beside the package. Not "any released copy": a ticket that is no undo brings none back. After the undo of a move the version stays refused, so the move is offered again only with another one. The tests are the table `an_undo_brings_back_only_the_copy_that_the_undone_change_took_out_or_replaced`, `undoing_the_move_to_the_package_brings_back_the_copy_the_product_had_and_no_other` and, with tickets, `the_check_lets_the_undo_of_a_move_...` in `products.rs` (needs a database; also the undo of an update).
- Merged is not running: when the release after the merge does not start, main has the new version and the product does not. The ticket stays open (in Backlog with "The newest ... is in, but the version with it does not start"), and the look must not close it for main's sake. Moved to To do it checks main itself, merges nothing and releases. It is closed as Done by the look once the released version holds its merge.
- Empty: a library with no tickets of its own, or one that came with mandalia, has no titles to list.
- Error: a product that does not fit sets its ticket aside and stays on its version. It must not get a simpler version or a troubleshooter.
- The look that follows a release runs before the released ticket is closed: what is new is read from merged tickets, closed or not.
- Reload and restart: the look works from the stored tickets (`takes`, `takes_tree`, resolution, `reverts`) and the two commits of the product (`main_commit`, `released_commit`) alone.
- Renamed: tickets, records and the shelf go by the first short name (`Product::home`), while an old `mandalia.json`, a page's request and `published()` carry any name it has had. The test is `a_renamed_library_keeps_who_uses_it_and_its_publishing` in `products.rs` (needs a database).
- A library removed from the computer: products with a copy keep it. Products with the package are served from GitHub's releases (below); while GitHub has named none, waiting update tickets are closed. One whose number is on main and does not run yet stays, and is never renewed without a newest version.
- The table of all cases is the test `the_table_of_cases_in_libraries_updates_rs_runs_for_a_package_as_well_as_for_a_copy`; add a row when a case is added. Its second part has a refused ticket beside an open one: one ticket a row cannot show that a rule is asked in one arm only.
- A ticket that starts asks again (`take_library`), since the library can move after the sweep: the database test `an_update_ticket_that_starts_does_not_take_a_version_the_person_refused` (`products.rs`).

## What the check asks of a new Petal

**What is there.** `web/tests/browser/themes.spec.ts` takes every entry of `lookChoices`, picks it in Settings, reloads and judges it (`theme-judge.ts` beside it):
- A color theme, except the usual one, has colors of its own by day and by lamplight. Only the variables the usual theme changes with the light count, so button colors alone are not enough.
- A typeface, except "System", names other fonts than the usual one, and the first of `--serif` and of `--sans` has `@font-face` files that load.
- A text size, except the usual one, changes the size of the words.
- No typeface asks for anything outside mandalia.

`tests/scenarios.mjs` ("every theme of Petal is saved") saves each one on a real instance. It gets the list from the volume of web's packages, through a container (`amongPackages` in `release/common.mjs`; in a release `web/node_modules` is not on the computer); without Docker, `web/tests/unit/release.test.ts` runs it against the mock in a folder without `web/`. `figures.spec.ts` (equal digits, and no Averia digits in another typeface) and `milestones.spec.ts` (the bar's colors can be told apart) go through the same list. So does the store's test in `crates/store/src/looks.rs`: a name with no rule at all in `tokens.css` stops there.

**How to get there.** The update ticket that takes in a new Petal runs `sh check --sealed`; `release/update.sh` runs `sh check`. Neither needs anything added for a new theme.

**Try it.** `npm run build && npx playwright test themes` in `web/`.

**What easily goes wrong.**
- A failure names the theme and what is wrong ("Sage: no colors by lamplight"). The theme is put right in Petal, released there and taken in again: never in `node_modules/petal`, and no theme gets an exception here.
- A failed earlier stage keeps the browser stages from running: put that right first, more may follow.
- mandalia's pages forbid fetching from elsewhere, so an outside font never leaves the browser: the internet test turns that rule off (`bypassCSP`) to see what a theme asks for.

## Libraries given out as packages

**What is there.** A library whose shared folder has a `package.json`. `crates/engine/src/github/packages.rs`: `number_package` (after the product's versions, every ten seconds) gives each change of that folder that runs a number: a version that was just finished gives its own, else the last number goes up, with a tag, in a row of `releases` marked `package_only`. `Store::releases` leaves those rows out, so planning, the Releases page and the number on Home go on as without a package; `Store::numbered` has them all. Publishing is the switch `products.publish_package`; `images/step/pack.mjs` runs `npm run pack` (or `npm pack`) and searches the file, `images/step/publish.mjs` searches the history, makes the repository public and puts the release there. `package_sha256` is written before the upload. Steps of products that use such a file reach GitHub through the relay (`uses_package`). The newest number of what a product uses comes from GitHub hourly.

There are two ways, chosen in the question (`products.publish_alone`). The whole product is the above. Only the package: `publish.mjs` (with `alone` in the job) makes a public repository named after the package, in the chosen place, with only GitHub's README (`auto_init`), and puts the releases there; the history is not searched or sent. `products.package_repo` is that repository, `releases.package_repo` says where a sent number first went when not to the product's own, so an old address stays known after a change of way (`Shelf::package_in`, `Store::package_repos`, which also holds the names a repository had before a rename).

**How to get there.** The library's page, How it runs, Libraries, Publishing. A product with such a package sees it under the same heading.

**Try it.** Mock: `/products/BOOK/how-it-runs`; "Publish it for everyone" is pressed and opens the question "Publish it for everyone?" with "The whole product" or "Only the package", where "Publish it" is the yes (`web/tests/browser/package.spec.ts`); or `PATCH /api/v1/products/BOOK {"publish_package":true,"package_only":true}`. The engine: `sh tools/database-tests.sh --sealed tests_with_a_stand_in` and `... a_product_with_such`. The whole way with real containers: the scenario "a library is published as a package" (needs Docker; `MAKES-LIBRARY HAS-PACKAGE` and `CHANGES-LIBRARY` in `images/step/scripted.mjs`). The pack container reaches only the relay's fixed names: a package fetched from GitHub, as Petal is, has to come from the npm cache it shares with the steps.

**What easily goes wrong.**
- Nothing is sent before the yes, or while the copy on GitHub is off. The whole product also waits until the copy has the commit; only the package does not, or a key in the history, which holds the copy back, would hold the package too. So the page offers publishing also without a repository yet (`ready` in `HowItRuns.tsx`).
- Only the package: a repository of that name that mandalia did not make is left alone and said (a package named like its product meets this). The mark is the repository's description, so do not reword it in `publish.mjs`.
- After a change of way, numbers already sent stay where they are, and the newest of them is sent to the new place too, at once and not with the next version (`releases.package_also`: it is in both; `package_repo` stays its first place, which is the address products get). Until that is done (the whole product waits for the copy on GitHub and the search of the history) the page goes on naming the place where the published version is, never "Nothing is published yet". A repository once public is not made private again, and the page says so in either way (`open`). The test is `a_change_of_way_is_carried_out_at_once_for_the_number_that_is_published_already`; a test that makes a new number before it switches does not show this.
- Cancel: the yes is given in Petal's `Dialog` (`web/src/parts/Package.tsx`). Cancel and Escape send nothing. It is no `Confirm`: that part is held and speaks of deleting, whatever its name says.
- A find (history or file) is said on the page and as a problem; nothing is made public for a find in the history. Tried again after ten minutes or when main moves.
- "That is fine": the finds are listed under the note (`products.publish_found`, `Finds` in `Package.tsx`), one line for each kind in a file with all its fingerprints, since no value is kept to tell places apart. The yes adds them to `github_allowed`, which the copy and both searches read, drops the line, and publishing is tried at once. The packed file is searched before the history, so a person can meet two rounds. A run that was under way at the yes writes nothing (it compares `allowed`), or it would bring the line back. Not listed, and with no yes: other content under a used number, and refs in the repository that mandalia did not put there. Screen: post a `package` with `found` to `/test/detail` (`package.spec.ts`).
- The notice of a font's licence (`fonts/LICENSE*` in the shared folder) may name its author, in the history and in the packed file. What the person said is no real key or address in the product passes in the packed file too (same `fingerprint` in `secrets.mjs`).
- A planned version with the next number keeps it: the package passes over it, and that version still comes out later, without becoming the package's when a higher number is out. A number the package has cannot be planned any more (`free_number`), and mandalia's own planning passes over it (`made_release`).
- An upload that stops leaves a draft with a half file: the next try removes it and sends the same content.
- A file there with other content is never replaced; newer versions still go.
- Stopping the publishing does not make the repository private, and its copy goes on being sent.
- Published whole, the same repository is the product's copy under On GitHub. That part goes by `products.github_public`, not by what was published (see [github-copies.md](github-copies.md), "Public or not"). Pictures: `node tests/shots.ts library-` in `web/`.
- Offline: fetched files stay in npm's cache volume; a lock file with checksums installs from it.

## A newer number reaches products by itself

**What is there.** `libraries/packaged.rs`. A product has a package when a `package.json` names a release address of the library's repository; `mandalia.json` does not name it. `Use` holds numbers (`Shelf::target`, `Shelf::holds`), and a copy from before of a library that is being published (`Shelf::moves_to`) counts as older, so its one update ticket moves it. A package whose repository this computer sends no number to (`Shelf::published_here`) is a library by the package's name: its newest number and checksum come from GitHub's latest release, asked hourly by `publish.mjs newest` (`Newest`, kept as `package_newest`; `Shelf::latest`). So a product gets the update ticket also where the library is no product. `Shelf::raise` rewrites the address in `package.json` and `package-lock.json`, and in the lock file the number and checksum, without npm. For a move the branch is main as it is; the check says it is still a copy (`not_taken`), and the builder gets `roles/move.md`. Why a product is behind: `why` in `updates.rs`.

**Try it.** Pages: `tests/browser/package.spec.ts` sets them with `POST /test/detail`. The whole way without the library: `sh tools/database-tests.sh --sealed a_library_that_is_not_here`.

**What easily goes wrong.**
- "Was published once" is not "is given out now". The numbers that were sent (`Given::out`) are for products that have the package. Whether a copy moves, and whether a builder is told of a package (`Shelf::address_for`), also asks the switch (`Given::on`) and, for a copy, whether what is out is older than the copy (`Given::coming`: numbers not sent yet or held up).
- Cancel: "Stop publishing" while a move is open. A waiting, held or set aside ticket is closed by the look; one a builder is at is closed at its next check (`move_is_off`). Products that have the package stay on it. A step may only fetch packages of libraries whose switch is on, or that the product's main has.
- Of a library published from here only the numbers sent from here count, never what GitHub names. Of any other the latest release counts, and only once GitHub's answer has a `sha256` for the file of that package's name: without it (offline, not asked yet, a release with no such file) nothing is filed and an open ticket that has not started is closed.
- The page lists such a package under its package name, by the version that runs (main where that does not have it), with why it is behind and the ticket (`say_why`). There is no "versions behind": only the newest number is known.
- A library removed from the computer is known by the package's name alone (`package_in`), so that what is merged and does not run keeps its ticket, and it goes on getting newer releases from GitHub.
- A version the person refused is not brought back under another name: a library that goes back gives old content a new number. `refused` also asks for every number and tree with that content (`Shelf::same_as`).
- Both pages ask `Shelf::shown`: the version that runs, and main only where that does not have the library. So until a move runs they show the copy.
- Petal's finder takes the release address since 0.4.2, and only from a repository named `petal`. `images/step/finder.mjs` no longer passes anything over.
- The daily look puts the finder where the product has the library (`Shelf::place`): `node_modules/<name>`, which may be a folder down (`web/`). A product without the library gets a ticket only when there is a package to add.

## Work noticed for a library

**What is there.** While building, a product notes a part that belongs in a library it uses: `discovered` with `product` (`results.rs`). The ticket lands in the library's backlog, with "... asked for this, while building KEY-1." in its text and as a comment, and is sorted like other noticed work. The briefs in `roles/` and `plugin/skills/mandalia/SKILL.md` say when work belongs in a library.

**How to get there.** The library's board, Backlog.

**Try it.** The scenario "a library gets the work noticed for it" (needs Docker); `work_noticed_for_a_library_is_filed_there` without.

**What easily goes wrong.**
- Only a library that is a product here and shares something has a backlog.
- Empty: without `product`, the work stays in the product that noticed it.
- Error: a refused name hands the whole answer back once. A library removed between the answer and the filing leaves the work where it was noticed.

## Tests of Petal's parts

mandalia tests its own pages; tests of the parts belong to Petal. MAND-59 and MAND-60 (e3509ce, 3610527) removed these here. The released Petal 0.4.2 has none of them, and its repository cannot be seen from a ticket here. The person decided in MDL-108: that ticket is finished once tickets in Petal ask for them. There are seven, each named below by its title; each first looks whether Petal has the test already, and its text holds the old test or every case of it, since Petal's steps cannot read this history. They are filed in Petal's backlog from the builder's answer (`discovered` with `product`), so no commit here shows them.

| Removed here | By | What it tests | Ticket for Petal |
|---|---|---|---|
| `web/tests/browser/effects.spec.ts`, `web/tests/browser/effects/App.tsx` | MAND-59 | 2 tests: each effect partway, and with reduced motion | Add the browser tests of the moving parts (effects.spec.ts) to Petal |
| `web/tests/browser/figures.spec.ts`, first test | MAND-59 | every digit equally wide in Petal's style sheet | Test that every digit of a changing number is equally wide |
| `template/tests/design-rules.spec.ts` | MAND-59 | 15 bad examples and a good one | Test that each design rule in rules.ts fails on a bad example |
| `web/tests/browser/dialog.spec.ts`, 2 tests | MAND-59 | Petal's `Toasts` over a `Dialog` | Test closing Toasts messages while a Dialog is open |
| `template/design/check.test.mjs` | MAND-59 | 78 cases of petal-check | Add the tests of petal-check (check.test.mjs) to Petal |
| `template/src/ui/order.test.ts`, `template/src/ui/roll.test.ts`, `template/src/ui/saver.test.ts` | MAND-59 | 9 unit tests of `order.ts`, `roll.ts` and `saver.ts` | Add the unit tests of order.ts, roll.ts and saver.ts to Petal |
| `web/tests/unit/contrast.test.ts` | MAND-60 | words against their ground at 4.5:1, in 6 color themes by day and by lamplight | Test that all words can be read in every color theme by day and by lamplight |
| `web/tests/unit/design-kit.test.ts` | MAND-59 | that the template's copy of the look had not drifted from mandalia's | None is needed: both use the one package now, so there are no two copies to compare. `web/scripts/petal-copies.mjs` fails when a copy comes back |

Both commits changed other test files too (`template/tests/design.spec.ts`, `web/tests/unit/template.test.ts`, mandalia's own browser tests): those still test mandalia's pages and the template, and stayed.

**Try it.** Read an old test with `git show e3509ce^:<path>` (`3610527^` for `contrast.test.ts`), put it in a folder under /tmp with a link to `web/node_modules`, and import from `petal`. On 0.4.2:
- The four browser tests pass, after one number in the first (fanned `Avatars` are 14 px further apart each, not 20) and with `expect` given first to `problems` in the third.
- `check.test.mjs`: 77 of 78 pass once `tokens.css` and `DESIGN.md` are read from the folder above `design/`. The other, `fill="#000"` in `public/a.svg`, is allowed now (a picture cannot see the page's variables): the ticket turns that case round.
- The 9 unit tests pass unchanged beside the parts.
- `contrast.test.ts` does not run as it is: it reads the selectors of the old `colors.css`, finds nothing in `tokens.css` and gets NaN. That is the test's reader, not a fault in the colors; its list of pairs is what the ticket hands over.

**What easily goes wrong.**
- A condition "Petal has the tests" can never be met or shown met from here: only the list above can be judged, against the two commits.
- The person's answer to a question, picked without words of their own, reaches the builder only. Review and the search for a cause judged this ticket by its old condition and refused it every time (a ticket in mandalia asks to show them the answers).
- Giving a ticket again is safe: the same title is added to the open ticket, not filed twice. Keep the titles exactly.

## Parts a product keeps of its own

**What is there.** A library that shares `design/drift.mjs` is watched. The contract with that script: it runs from the folder to look at, with the library in `vendor/<slug>` (mandalia's own check runs each finder among `web/`'s packages from web, template, crates and images: `web/scripts/drift.sh`, on the computer in a sealed step and in a container with the volume of packages in a release, and it fails when it finds no finder or a folder is missing); one line a finding; `exception: ...` lines are what is kept on purpose, with the reason; it ends with an error when something is left. It exits 0 only when nothing is left, and also then prints its exceptions (`exception: file:line: reason`), with no heading or total. It is run through `images/step/finder.mjs` (see above), which also accepts what Petal's released finder does differently: a last line `N findings, M exceptions` and `exception file:line:` without the first colon. Checks run it (`images/step/check.mjs`, and `check` for mandalia itself, which goes by the exit code alone). The library's own checks try it too: for a product with `shares` whose folder holds the finder, `check_commit` puts `shares` and `slug` in the plan, and `check.mjs` copies the folder to `vendor/<slug>` in an empty temporary folder, runs the finder there and from an empty folder below, and wants exit 0 and nothing but exception lines (failure `drift:<slug>`, never blamed on main). `libraries/leftovers.rs` looks daily through every other product, keeps the one "Use ... instead of own parts" ticket (label `leftovers:<slug>`), and lists new exceptions for the reviewer in `/in/exceptions.md`.

**How to get there.** The library's page, How it runs: every product, what it has of it, what is left and why. A product's own page has one line.

**Try it.** The mock's second product is such a library. The scenario "a library finds the parts a product keeps of its own" (needs Docker).

**What easily goes wrong.**
- The library's own check sees an empty product only. A finder that exits 0 with findings, or words a finding or an exception wrongly, only when there is something to find, passes it.
- A finder that ends with an error and prints nothing broke: the page says it could not be looked through, and no ticket changes.
- A ticket mandalia closes itself loses the label. One with the label that is closed was finished, or dropped by the person, and then none is filed again. Nor after Undo (`store.undone()`; the ticket itself stays Done), nor after a simpler version, which no longer asks for the command to pass.
- The page counts what the newest finder says. A ticket for a product with an older version or a copy asks only for what the finder in that one says (`asks`): more would bring in a version the person refused or that does not fit. What a newer version adds is the update ticket's job.
- In a product that uses the library, an Undo that brings an own part back fails its check, like any change.
- Nothing is filed while a ticket labelled `moves-to-library` is open, or when main moved since the look.
- A leftover that main has too is never blamed on main: the ticket at hand removes it.
