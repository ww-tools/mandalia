import type { State } from "../api/shapes.ts";
import { count } from "../words/words.ts";
import "./app.css";

const list = new Intl.ListFormat("en");

/** Why fewer tickets are built than could be: memory is short, room is kept for apps, or the computer is small. */
export function Turns({ state }: { state: State }) {
  const apps = state.apps_in_the_way;
  if (state.waits_for_memory) {
    return (
      <p className="soft turns">
        Ready tickets wait until this computer has more free memory.{apps.length > 0 && ` Room is also kept for ${list.format(apps)}.`}
      </p>
    );
  }
  if (apps.length > 0) return <p className="soft turns">Room on this computer is kept for {list.format(apps)}, so fewer tickets are built at once for now.</p>;
  if (state.takes_turns === null) return null;
  return (
    <p className="soft turns">
      This computer can carry only {count(state.takes_turns, "ticket")} at once, fewer than one for each of your {state.products.length} products, so they take
      turns.
    </p>
  );
}
