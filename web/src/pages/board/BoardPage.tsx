import type { DragEvent } from "react";
import { Link, ScrollColumns } from "../../../../vendor/petal/ui";
import { useMatches } from "../../../../vendor/petal/ui/scroller.ts";
import type { State } from "../../api/shapes.ts";
import type { Status } from "../../api/types/Status.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { Turns } from "../../app/Turns.tsx";
import { Under } from "../../app/under.tsx";
import { fetched, useSteadyQuery } from "../../data/cache.ts";
import { ticketsPath } from "../../data/tickets.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { HoursWait } from "../../parts/HoursWait.tsx";
import { isKey, keysOf, STATUS } from "../../words/words.ts";
import { TicketPanel } from "../ticket/TicketPanel.tsx";
import { BoardSkeleton } from "./BoardSkeleton.tsx";
import { Column } from "./Column.tsx";
import { Filters } from "./Filters.tsx";
import { type DragControl, useDrag } from "./useDrag.ts";
import { PHONE } from "./usePlace.ts";
import "./board.css";

function inColumn(tickets: readonly Ticket[], status: Status): Ticket[] {
  const own = tickets.filter((t) => t.status === status && t.type !== "epic");
  return status === "done" ? own.sort((a, b) => (b.closed_at ?? "").localeCompare(a.closed_at ?? "")) : own;
}

/** Whether a product that is being sorted has a ticket here that the sorting looks at. */
function beingSorted(state: State, backlog: readonly Ticket[]): boolean {
  return state.products.some((p) => p.sorting && backlog.some((t) => t.product_id === p.id && !t.parked && t.assignee === "claude"));
}

/** The tabs of a phone stay under the top bar, and the column's name under them: it has to know how high they are. */
function measured(ways: HTMLElement): () => void {
  const page = ways.parentElement;
  const sizes = new ResizeObserver(() => page?.style.setProperty("--ways-height", `${ways.offsetHeight}px`));
  sizes.observe(ways);
  return () => {
    sizes.disconnect();
    page?.style.removeProperty("--ways-height");
  };
}

/** Above which card the pointer is: a card counts until its middle. */
function cardBelow(column: Element): (y: number) => string | null {
  return (y) => {
    for (const card of column.querySelectorAll<HTMLElement>("[data-key]")) {
      const box = card.getBoundingClientRect();
      if (y < box.top + box.height / 2) return card.dataset.key ?? null;
    }
    return null;
  };
}

/** The column under the pointer, its whole height and its name with it. */
function columnUnder(event: DragEvent): { status: Status; column: Element } | null {
  const column = event.target instanceof Element ? event.target.closest(".column") : null;
  const status = column?.querySelector<HTMLElement>("[data-status]")?.dataset.status ?? "";
  return column && isKey(STATUS, status) ? { status, column } : null;
}

interface Props {
  state: State;
  address: Address;
  tickets: readonly Ticket[];
  drag: DragControl;
}

function Board({ state, address, tickets, drag }: Props) {
  // A phone shows one column at a time, chosen above it.
  const phone = useMatches(PHONE);
  const asked = address.query.get("column") ?? "";
  const front = isKey(STATUS, asked) ? asked : "in_progress";
  return (
    <>
      {phone && (
        <nav ref={measured} className="column-ways ways" aria-label="Columns">
          {keysOf(STATUS).map((s) => (
            <Link key={s} go={go} href={withQuery(address, { column: s })} className="way figures" aria-current={s === front ? "page" : undefined}>
              {STATUS[s]} {inColumn(tickets, s).length}
            </Link>
          ))}
        </nav>
      )}
      {/* biome-ignore lint/a11y/noStaticElementInteractions: every move is also in a card's Move menu */}
      <div
        className="board"
        onDragOver={(event) => {
          const under = columnUnder(event);
          if (under === null || !drag.accepts(under.status)) return;
          event.preventDefault();
          drag.over(under.status, cardBelow(under.column)(event.clientY));
        }}
        onDrop={(event) => {
          event.preventDefault();
          const under = columnUnder(event);
          if (under !== null) drag.drop(inColumn(tickets, under.status));
        }}>
        <ScrollColumns
          label="Board"
          columns={(phone ? [front] : keysOf(STATUS)).map((s) => ({
            id: s,
            // How many it holds, as a column's end is out of sight. On a phone the tab above says it.
            name: phone ? STATUS[s] : `${STATUS[s]} ${inColumn(tickets, s).length}`,
            children: (
              <Column
                status={s}
                tickets={inColumn(tickets, s)}
                usual={state.usual}
                address={address}
                drag={drag}
                place={`${ticketsPath(address.query, ["status"])} ${s}`}
                sorting={s === "backlog" && beingSorted(state, inColumn(tickets, s))}
              />
            ),
          }))}
        />
      </div>
    </>
  );
}

export function BoardPage({ state, address }: { state: State; address: Address }) {
  const loaded = useSteadyQuery<Ticket[]>(ticketsPath(address.query, ["status"]));
  const drag = useDrag();
  const { data, error } = fetched(loaded);
  return (
    <main className="with-panel">
      <div className="page board-page">
        <h1 className="unseen">Board</h1>
        <Under>
          <Filters state={state} address={address} />
        </Under>
        <Turns state={state} />
        <HoursWait state={state} />
        {data !== undefined ? <Board state={state} address={address} tickets={data} drag={drag} /> : null}
        {data === undefined && error === null && <BoardSkeleton />}
        {error !== null && <p className="needs">{error.message}</p>}
      </div>
      <TicketPanel state={state} address={address} />
    </main>
  );
}
