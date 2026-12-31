import { type CSSProperties, useMemo, useRef, useState } from "react";
import { Button, Radios, When } from "../../../../vendor/petal/ui";
import type { ProductDetail, State } from "../../api/shapes.ts";
import type { MilestoneEdit } from "../../api/types/MilestoneEdit.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { Under } from "../../app/under.tsx";
import { attempt, fetched, put, send, useSteadyQuery } from "../../data/cache.ts";
import { ticketsPath } from "../../data/tickets.ts";
import type { Address } from "../../data/url.ts";
import { day, useMinute } from "../../words/time.ts";
import { Filters } from "../board/Filters.tsx";
import { TicketPanel } from "../ticket/TicketPanel.tsx";
import { Axis, LEGEND } from "./Chart.tsx";
import { barsOf, chainOf, ZOOMS, zoomFor } from "./model.ts";
import { type Ends, ProductRows } from "./ProductRows.tsx";
import { useView, xOf } from "./view.ts";
import { Waits } from "./Waits.tsx";
import "./timeline.css";

/** As many open tickets of a milestone as leave the rest of it in sight without scrolling. */
function roomFor(): number {
  return innerWidth <= 700 ? Math.max(4, Math.floor((innerHeight - 570) / 54)) : Math.max(4, Math.floor((innerHeight - 610) / 37));
}

/** Saves a milestone's last day, shown at once. */
async function save({ product, id, day }: Ends): Promise<boolean> {
  put<ProductDetail>(`/products/${product}`, (d) => ({ ...d, milestones: d.milestones.map((m) => (m.id === id ? { ...m, due_on: day } : m)) }));
  const body: MilestoneEdit = { due_on: day };
  return (await attempt(send("PATCH", `/milestones/${id}`, body, ["tickets", "state"]))) !== null;
}

function Chart({ state, tickets, address }: { state: State; tickets: readonly Ticket[]; address: Address }) {
  const now = useMinute();
  const chart = useRef<HTMLDivElement>(null);
  const [folds, setFolds] = useState<ReadonlyMap<string, boolean>>(new Map());
  const [pointed, setPointed] = useState<string | null>(null);
  const [changed, setChanged] = useState<Ends | null>(null);
  const shown = state.products.filter((p) => tickets.some((t) => t.product_id === p.id));
  const bars = useMemo(
    () =>
      new Map(
        [...new Set(tickets.map((t) => t.product_id))].map((id) => [
          id,
          barsOf(
            tickets.filter((t) => t.product_id === id),
            now,
          ),
        ]),
      ),
    [tickets, now],
  );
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
  const keep = useMemo(() => (chosen === null ? new Set<string>() : chainOf(chosen, tickets)), [chosen, tickets]);
  const active = pointed ?? chosen;
  const chain = useMemo(() => (active === null ? new Set<string>() : chainOf(active, tickets)), [active, tickets]);
  const point = (target: EventTarget): void => setPointed(target instanceof Element ? (target.closest("[data-key]")?.getAttribute("data-key") ?? null) : null);
  const onEnd = async (next: Ends): Promise<void> => {
    // Moved again before it was taken back: the day to go back to stays the first one.
    const before = changed?.id === next.id ? changed.before : next.before;
    if (await save(next)) setChanged({ ...next, before });
  };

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
            <Button
              onPress={async () => {
                if (await save({ ...changed, day: changed.before })) setChanged(null);
              }}>
              Undo
            </Button>
          </>
        )}
      </p>
      {/* biome-ignore lint/a11y/useSemanticElements: not a form's set of fields */}
      <div
        ref={chart}
        className="tl-chart"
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
              limit={roomFor()}
              chain={chain}
              keep={keep}
              onEnd={(next) => void onEnd(next)}
            />
          ))}
        </div>
        <Waits chart={chart} chain={chain} tickets={tickets} />
      </div>
      {LEGEND}
    </>
  );
}

export function TimelinePage({ state, address }: { state: State; address: Address }) {
  const loaded = useSteadyQuery<Ticket[]>(ticketsPath(address.query));
  return (
    <main className="with-panel">
      <div className="page">
        <h1 className="unseen">Timeline</h1>
        <Under>
          <Filters state={state} address={address} about={false} few />
        </Under>
        <When {...fetched(loaded)} rows={14} height={36}>
          {(tickets) => (tickets.length === 0 ? <p className="gone">No tickets to show.</p> : <Chart state={state} tickets={tickets} address={address} />)}
        </When>
      </div>
      <TicketPanel state={state} address={address} />
    </main>
  );
}
