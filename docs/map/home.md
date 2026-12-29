# Home: a product's row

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
