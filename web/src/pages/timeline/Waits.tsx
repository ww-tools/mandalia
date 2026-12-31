import { type RefObject, useLayoutEffect, useState } from "react";
import type { Ticket } from "../../api/types/Ticket.ts";

/** Lines from the end of each bar of the chain to those that wait for it, where both are drawn. */
export function Waits({ chart, chain, tickets }: { chart: RefObject<HTMLElement | null>; chain: ReadonlySet<string>; tickets: readonly Ticket[] }) {
  const [lines, setLines] = useState<readonly { key: string; d: string }[]>([]);
  // After every drawing: rows move when folds open and the drawing moves through time.
  useLayoutEffect(() => {
    const box = chart.current?.getBoundingClientRect();
    const bar = (key: string) => chart.current?.querySelector(`[data-bar="${key}"]`)?.getBoundingClientRect();
    const next = tickets.flatMap((t) =>
      !chain.has(t.key)
        ? []
        : t.waits_for.flatMap((first) => {
            const from = bar(first);
            const to = bar(t.key);
            if (box === undefined || from === undefined || to === undefined) return [];
            const x = from.right - box.left;
            const end = to.left - box.left;
            const d = `M${x} ${from.y + from.height / 2 - box.top} H${Math.max(x + 6, end - 6)} V${to.y + to.height / 2 - box.top} H${end}`;
            return [{ key: `${first} ${t.key}`, d }];
          }),
    );
    setLines((old) => (JSON.stringify(old) === JSON.stringify(next) ? old : next));
  });
  return (
    <svg className="tl-waits" aria-hidden="true">
      {lines.map((l) => (
        <path key={l.key} d={l.d} />
      ))}
    </svg>
  );
}
