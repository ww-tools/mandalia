import type { State } from "../api/shapes.ts";
import { count } from "../words/words.ts";
import "./app.css";

const list = new Intl.ListFormat("en");

/** Why fewer tickets are built than could be: apps take the room, or the computer is small. */
export function Turns({ state }: { state: State }) {
  const apps = state.apps_in_the_way;
  if (apps.length > 0)
    return (
      <p className="soft turns">
        {list.format(apps)} {apps.length === 1 ? "is" : "are"} using a large part of this computer, so fewer tickets are built at once for now.
      </p>
    );
  if (state.takes_turns === null) return null;
  return (
    <p className="soft turns">
      This computer can carry only {count(state.takes_turns, "ticket")} at once, fewer than one for each of your {state.products.length} products, so they take
      turns.
    </p>
  );
}
