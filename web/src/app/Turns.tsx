import type { State } from "../api/shapes.ts";
import { count } from "../words/words.ts";
import "./app.css";

/** Nothing while the computer can carry one ticket for each product. */
export function Turns({ state }: { state: State }) {
  if (state.takes_turns === null) return null;
  return (
    <p className="soft turns">
      This computer can carry only {count(state.takes_turns, "ticket")} at once, fewer than one for each of your {state.products.length} products, so they take
      turns.
    </p>
  );
}
