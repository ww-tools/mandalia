import type { State } from "../api/shapes.ts";
import { attempt, put, send } from "./cache.ts";

/** The order mandalia last had, to go back to when a change of it cannot be saved. */
let saved: readonly number[] = [];
let waiting = 0;
let queue: Promise<void> = Promise.resolve();

/** Shows the products in this order. One that is not named goes to the end, as in mandalia. */
function show(ids: readonly number[]): void {
  const at = (id: number): number => (ids.includes(id) ? ids.indexOf(id) : ids.length);
  put<State>("/state", (s) => ({ ...s, products: [...s.products].sort((a, b) => at(a.id) - at(b.id)) }));
}

/** Shows the new order at once and saves it, one change after another, so that the last one wins. */
export function saveOrder(before: readonly number[], ids: readonly number[]): void {
  if (waiting === 0) saved = before;
  waiting += 1;
  show(ids);
  queue = queue.then(async () => {
    const done = await attempt(send("POST", "/products/order", { ids }, ["state"]).then(() => true));
    waiting -= 1;
    if (done) saved = ids;
    // mandalia may not be answering, so the rows cannot wait to be fetched again.
    else if (waiting === 0) show(saved);
  });
}
