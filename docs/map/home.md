# Home: a product's row

## Put the products in order

**What is there.** `web/src/pages/home`: the box for an idea, the questions, and "Your products" (`ProductList.tsx`, one `ProductRow.tsx` each). With two or more products every row has a handle (`web/src/parts/Handle.tsx`): pressed, a menu with "Move up", "Move down" and "Move to the top"; dragged, or held by a finger and then dragged, the row lifts and the others make room (Petal's `useReorder`). Saved at once by `POST /products/order` (`web/src/data/productOrder.ts`), column `products.place`.

**The order.** `Store::products_as_shown` is what a person sees (`/state`, so Home, every choice of product, the timeline, the Products tab and `mandalia product list`; who uses a library). `Store::products` stays in the order of the ids for everything the engine does. The library lists of a product's page are put in order in the browser (`parts/Libraries.tsx`).

**Get there.** mandalia opens on it.

**Try it.** `npx playwright test order` in `web/`, after `npm run build`. By hand on the stand-in server: drag the last handle up, reload, look at the choice of product on the board. A finger needs a touch screen or the browser's device view.

**What easily goes wrong.**
- Cancel: Escape while dragging puts the row back. A press without moving opens the menu; the click that ends a drag must not.
- Error: the row goes back in the browser itself, since a mandalia that does not answer cannot be asked for the old order.
- Empty and one: no handle.
- Reload and two windows: the order comes from mandalia; the last change wins. A product a window did not know of goes to the end.
- A row that changes place can lose the focus; the list gives it back to the handle.
- A finger that does not rest on the handle scrolls the page: the handle must keep `touch-action: pan-y`, and `touchmove` is stopped only once held.

## See how a product stands, and open, stop or start it
- There (`ProductRow.tsx`, `parts/ProductRun.tsx`): the name with its version, then "Running" and its address, or a sentence on why not; "Open" and "Stop" while it runs, "Start" when it is stopped or could not run. An idea still being planned shows its words and no such button. What happens behind them is in [products.md](products.md).
- Get there: Home. The name, or a press on the row beside its buttons and links, opens [the product's page](product-page.md).
- Try: on the mock server, PDF Binder runs and Book Club Votes is stopped. Press "Stop" on PDF Binder: it reads "Stopped" with a "Start" button, and a message says Book Club Votes cannot reach it.
- Goes wrong: the address is a link only while it runs. On a phone's https address it is a port, not the name (`addressOf`). mandalia's own row (`POST /test/itself`) says "This is the app you are using" and has "Open" and "Ask for a change", but no "Stop" or "Start".

## Ask for a change, or read the plan
- Get there: Home, the last button of the row.
- There: "Ask for a change" opens a field under the row, with "Ask for this change" and "Close". While a plan is open the button is a link instead, "Read the plan" (ready to read) or "See the plan", and the row says which.
- Try: press "Ask for a change" on PDF Binder, type in "What should change in PDF Binder?", press "Ask for this change": the address becomes `/plan/3`. "Read the plan" on Book Club Votes leads to `/plan/2`.
- Goes wrong: "Close", a reload and leaving the page lose what was typed. The engine refuses a request of fewer than 4 letters (the mock takes any).

## See what is going on with it
- Get there: Home, the middle of the row; "GitHub" is under when it last changed.
- There: how many tickets are open and finished, the tickets being worked on now (`parts/TicketWork.tsx`), when it last changed, and "GitHub" once it has a copy there. In the look of something stuck (class `stuck`; the accent color beside it is "A change is ready for you to read", class `needs`): the note that its folder on this computer could not be brought up to date (`folder_note`, from `hand_over` in `crates/engine/src/products.rs`), and the note that changes on GitHub do not fit. Other notes on the copy are only on the product's page.
- Try: "GitHub" on PDF Binder opens its repository in a new tab and the page stays. For the folder note, read `GET /api/v1/state`, set a product's `folder_note` and send its `products` to `POST /test/state`: the note shows under the tickets being worked on. The other note shows the same way for a `github_note` that begins "The changes on GitHub do not fit".
- Goes wrong: a new idea has no ticket counts. A folder with unsaved changes of the person's is left as it is, and the note stays until a later hand-over works.

## Try a finished milestone
- There (`ToTry.tsx`): "Ready for you to try", between the questions and "Your products". Each finished milestone with done work says what to try (its plan's `try_it`, or a general sentence), with "Open" or "Start", and "I tried it". `to_try` of `/state`, column `milestones.tried_at`.
- Get there: Home. On the mock server "Put files together" of PDF Binder waits.
- Try: `npx playwright test to-try`. By hand: press "I tried it", reload: the section stays gone.
- Goes wrong: opening the product does not take it off, only "I tried it" does. There is no undo; a milestone opened again and finished again is asked about again. None left: no section. Those of a removed product are left out by `milestones_to_try`. mandalia's own row has no "Open". Milestones finished before this existed were marked tried by migration 0030. The mock repeats the rule (`toTry` in `tests/mock/server.ts`).
