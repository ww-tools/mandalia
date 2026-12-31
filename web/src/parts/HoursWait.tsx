import { Button } from "../../../vendor/petal/ui";
import type { HoursLine, State } from "../api/shapes.ts";
import { send } from "../data/cache.ts";
import { DAY, until, useMinute } from "../words/time.ts";
import "./hours-wait.css";

const NAMES = { tickets: "Tickets", hunts: "Performance hunts" } as const;
const MONTH = 30 * DAY;

/** What to say about one row of hours, if anything: it waits, or it works outside them because the person said so. */
function said(name: string, line: HoursLine, now: number): { words: string; lifted: boolean } | null {
  if (line.lifted_until !== null) {
    const ends = Date.parse(line.lifted_until) - now > MONTH ? "until you take that back" : `until ${until(line.lifted_until)}`;
    return { words: `${name} work now, outside their hours, ${ends}.`, lifted: true };
  }
  if (line.open || line.waiting === 0 || (line.next !== null && Date.parse(line.next) <= now)) return null;
  return { words: line.next === null ? `${name} wait: no hour is chosen for them.` : `${name} go on at ${until(line.next)}.`, lifted: false };
}

/** "Tickets go on at 10 PM", with "Work now", and the same place to take that back. */
export function HoursWait({ state, small = false }: { state: State; small?: boolean }) {
  const now = useMinute();
  const lines = (["tickets", "hunts"] as const).map((purpose) => {
    const line = state.hours[purpose];
    const it = said(NAMES[purpose], line, now);
    if (it === null) return null;
    return (
      <p key={purpose} className={small ? "hours-wait stuck" : "hours-wait"}>
        <span>{it.words}</span>{" "}
        <Button kind={small ? "bare" : "second"} onPress={() => send(it.lifted ? "DELETE" : "POST", `/hours/${purpose}/now`, undefined, ["state"])}>
          {it.lifted ? "Keep to the hours" : "Work now"}
        </Button>
      </p>
    );
  });
  // In the status line they are two of its own things.
  if (small) return lines;
  return lines.some((line) => line !== null) ? <div className="hours-waits">{lines}</div> : null;
}
