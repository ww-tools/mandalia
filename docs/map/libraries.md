# Libraries

**What is there.** A product shares one folder (`"shares"`), others hold a copy in `vendor/<slug>` (`"libraries"`). A version is the folder's Git tree. `crates/engine/src/libraries.rs` says which copies are released ones; `libraries/updates.rs` puts newer ones into the products through a ticket with `takes` ("Take in the newest ..."), filed after a release and every ten seconds.

**How to get there.** Settings, Products, a product: its libraries and how old each copy is. The update ticket is on the using product's board.

**Try it.** `node tests/scenarios.mjs` with "a library" against a scripted instance (needs Docker). Without it, the tests in `libraries/updates.rs` drive the sweep on real repositories.

**What easily goes wrong.**
- Cancel: an update ticket the person drops or undoes is not filed again until the library has a newer version. One mandalia closes itself (nothing was left to do, say the version was undone before it landed) forgets its version (`takes_tree` empty), so that version coming back is filed again.
- Empty: a library with no tickets of its own, or one that came with mandalia, has no titles to list.
- Error: a product that does not fit sets its ticket aside and stays on its copy. It must not get a simpler version or a troubleshooter.
- Reload and restart: the sweep works from the stored tickets (`takes`, `takes_tree`) alone.
- A library removed from the computer: waiting update tickets are closed, copies stay.
