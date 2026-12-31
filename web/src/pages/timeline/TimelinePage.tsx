import { type CSSProperties, useMemo, useRef, useState } from "react";
import { Button, Radios, When } from "../../../../vendor/petal/ui";
import type { State } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { Under } from "../../app/under.tsx";
import { fetched, useSteadyQuery } from "../../data/cache.ts";
import { FILTERS, ticketsPath } from "../../data/tickets.ts";
import type { Address } from "../../data/url.ts";
import { day, useMinute } from "../../words/time.ts";
import { Filters } from "../board/Filters.tsx";
import { TicketPanel } from "../ticket/TicketPanel.tsx";
import { Axis, LEGEND } from "./Chart.tsx";
import { useEnds } from "./ends.ts";
import { barsOf, chainOf, ZOOMS, zoomFor } from "./model.ts";
import { ProductRows } from "./ProductRows.tsx";
import { useLong } from "./room.ts";
import { useView, xOf } from "./view.ts";
import { Waits } from "./Waits.tsx";
import "./timeline.css";

interface ChartProps {
  state: State;
  /** The tickets the filters leave, which are drawn. */
  tickets: readonly Ticket[];
  /** All of the same products: when a ticket is expected does not depend on what is looked for. */
  all: readonly Ticket[];
  address: Address;
}

function Chart({ state, tickets, all, address }: ChartProps) {
  const now = useMinute();
  const chart = useRef<HTMLDivElement>(null);
  const [folds, setFolds] = useState<ReadonlyMap<string, boolean>>(new Map());
  const [pointed, setPointed] = useState<string | null>(null);
  const { changed, moving, move } = useEnds();
  const long = useLong(chart);
  const shown = state.products.filter((p) => tickets.some((t) => t.product_id === p.id));
  const reckoned = useMemo(
    () =>
      new Map(
        [...new Set(all.map((t) => t.product_id))].map((id) => [
          id,
          barsOf(
            all.filter((t) => t.product_id === id),
            now,
          ),
        ]),
      ),
    [all, now],
  );
  const bars = useMemo(() => {
    const found = new Set(tickets.map((t) => t.key));
    return new Map([...reckoned].map(([id, own]) => [id, new Map([...own].filter(([key]) => found.has(key)))]));
  }, [reckoned, tickets]);
  const fitting = useMemo(
    () =>
      zoomFor(
        [...bars.values()].flatMap((b) => [...b.values()]),
        now,
      ),
    [bars, now],
  );
  const { view, handlers, dragged, today, choose } = useView(chart, fitting, now);
  const chosen = address.query.get("ticket");
  const keep = useMemo(() => (chosen === null ? new Set<string>() : chainOf(chosen, all)), [chosen, all]);
  const active = pointed ?? chosen;
  const chain = useMemo(() => (active === null ? new Set<string>() : chainOf(active, all)), [active, all]);
  const point = (target: EventTarget): void => setPointed(target instanceof Element ? (target.closest("[data-key]")?.getAttribute("data-key") ?? null) : null);
  return (
    <>
      <div className="tl-tools">
        <Radios label="Zoom" words={ZOOMS} value={view.zoom} onChoose={choose} />
        <Button onPress={today}>Today</Button>
      </div>
      <p className="tl-changed" aria-live="polite">
        {changed !== null && (
          <>
            <span>
              {changed.name} now ends {changed.day === null ? "on no set day" : day(changed.day)}.
            </span>
            <Button onPress={() => move({ ...changed, day: changed.before, before: changed.day })}>Undo</Button>
          </>
        )}
      </p>
      {/* biome-ignore lint/a11y/useSemanticElements: not a form's set of fields */}
      <div
        ref={chart}
        // Room for "Back to top" among rows that are links as a whole, once the page is long enough for it to come.
        className={long ? "tl-chart to-top-strip" : "tl-chart"}
        role="group"
        aria-label="Timeline. The arrow keys move through time, Home goes back to today."
        // biome-ignore lint/a11y/noNoninteractiveTabindex: the arrow keys move what it shows
        tabIndex={0}
        style={{ "--now": `${xOf(view, now)}px` } as CSSProperties}
        {...handlers}
        onPointerOver={(event) => point(event.target)}
        onPointerLeave={() => setPointed(null)}
        onFocus={(event) => point(event.target)}
        onClickCapture={(event) => {
          if (dragged.current) event.stopPropagation();
          dragged.current = false;
        }}>
        <Axis view={view} />
        <div className="tl-body">
          {shown.map((p) => (
            <ProductRows
              key={p.id}
              product={p}
              bars={bars.get(p.id) ?? new Map()}
              view={view}
              address={address}
              folds={folds}
              fold={(key, open) => setFolds((old) => new Map(old).set(key, open))}
              many={shown.length > 1}
              chain={chain}
              keep={keep}
              onEnd={move}
              reckoned={reckoned.get(p.id) ?? new Map()}
              moving={moving}
            />
          ))}
        </div>
        <Waits chart={chart} chain={chain} tickets={all} />
      </div>
      {LEGEND}
    </>
  );
}

export function TimelinePage({ state, address }: { state: State; address: Address }) {
  const loaded = useSteadyQuery<Ticket[]>(ticketsPath(address.query));
  const whole = useSteadyQuery<Ticket[]>(
    ticketsPath(
      address.query,
      FILTERS.filter((name) => name !== "product"),
    ),
  );
  return (
    <main className="with-panel">
      <div className="page">
        <h1 className="unseen">Timeline</h1>
        <Under>
          <Filters state={state} address={address} about={false} few />
        </Under>
        <When {...fetched(loaded)} rows={14} height={36}>
          {(tickets) =>
            tickets.length === 0 ? (
              <p className="gone">No tickets to show.</p>
            ) : (
              <When {...fetched(whole)} rows={14} height={36}>
                {(all) => <Chart state={state} tickets={tickets} all={all} address={address} />}
              </When>
            )
          }
        </When>
      </div>
      <TicketPanel state={state} address={address} />
    </main>
  );
}
