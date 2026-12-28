import type { State } from "../../api/shapes.ts";
import type { Status } from "../../api/types/Status.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { Turns } from "../../app/Turns.tsx";
import { useSteadyQuery } from "../../data/cache.ts";
import { ticketsPath } from "../../data/tickets.ts";
import { type Address, withQuery } from "../../data/url.ts";
import { Link } from "../../ui/Link.tsx";
import { When } from "../../ui/Waiting.tsx";
import { isKey, keysOf, STATUS } from "../../words/words.ts";
import { TicketPanel } from "../ticket/TicketPanel.tsx";
import { BoardSkeleton } from "./BoardSkeleton.tsx";
import { Column } from "./Column.tsx";
import { Filters } from "./Filters.tsx";
import { useDrag } from "./useDrag.ts";
import "./board.css";

function inColumn(tickets: readonly Ticket[], status: Status): Ticket[] {
  const own = tickets.filter((t) => t.status === status && t.type !== "epic");
  return status === "done" ? own.sort((a, b) => (b.closed_at ?? "").localeCompare(a.closed_at ?? "")) : own;
}

/** Whether a product that is being sorted has a ticket here that the sorting looks at. */
function beingSorted(state: State, backlog: readonly Ticket[]): boolean {
  return state.products.some((p) => p.sorting && backlog.some((t) => t.product_id === p.id && !t.parked && t.assignee === "claude"));
}

export function BoardPage({ state, address }: { state: State; address: Address }) {
  const loaded = useSteadyQuery<Ticket[]>(ticketsPath(address.query, ["status"]));
  const drag = useDrag();
  const asked = address.query.get("column") ?? "";
  const narrow = isKey(STATUS, asked) ? asked : "in_progress";
  return (
    <main className="with-panel">
      <div className="page board-page">
        <h1 className="unseen">Board</h1>
        <Filters state={state} address={address} />
        <Turns state={state} />
        <When of={loaded} meanwhile={<BoardSkeleton />}>
          {(tickets) => (
            <>
              <nav className="column-tabs tabs" aria-label="Columns">
                {keysOf(STATUS).map((s) => (
                  <Link key={s} to={withQuery(address, { column: s })} className="tab figures" current={s === narrow}>
                    {STATUS[s]} {inColumn(tickets, s).length}
                  </Link>
                ))}
              </nav>
              <div className="board">
                {keysOf(STATUS).map((s) => (
                  <Column
                    key={s}
                    status={s}
                    tickets={inColumn(tickets, s)}
                    usual={state.usual}
                    address={address}
                    drag={drag}
                    sorting={s === "backlog" && beingSorted(state, inColumn(tickets, s))}
                    front={s === narrow}
                  />
                ))}
              </div>
            </>
          )}
        </When>
      </div>
      <TicketPanel state={state} address={address} />
    </main>
  );
}
