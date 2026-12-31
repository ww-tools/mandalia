import { useState } from "react";
import { When } from "../../../../vendor/petal/ui";
import type { State } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { Under } from "../../app/under.tsx";
import { fetched, useSteadyQuery } from "../../data/cache.ts";
import { ticketsPath } from "../../data/tickets.ts";
import type { Address } from "../../data/url.ts";
import { TicketPanel } from "../ticket/TicketPanel.tsx";
import { BulkBar } from "./BulkBar.tsx";
import { Filters } from "./Filters.tsx";
import { sorted } from "./sort.ts";
import { TicketTable } from "./TicketTable.tsx";
import "./list.css";

function Rows({ tickets, address }: { tickets: readonly Ticket[]; address: Address }) {
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  // What the reports page opens: the tickets of one day, by their keys.
  const only = address.query.get("only")?.split(",");
  const rows = sorted(only === undefined ? tickets : tickets.filter((t) => only.includes(t.key)), address.query.get("sort"));
  // A ticket that a filter has hidden must not be changed unseen.
  const chosen = rows.filter((t) => picked.has(t.key)).map((t) => t.key);
  const pick = (keys: readonly string[], on: boolean): void => {
    const next = new Set(picked);
    for (const key of keys) {
      if (on) next.add(key);
      else next.delete(key);
    }
    setPicked(next);
  };
  return (
    <>
      <BulkBar chosen={chosen} onClear={() => setPicked(new Set())} />
      <TicketTable tickets={rows} address={address} picked={new Set(chosen)} onPick={pick} />
    </>
  );
}

export function ListPage({ state, address }: { state: State; address: Address }) {
  const loaded = useSteadyQuery<Ticket[]>(ticketsPath(address.query));
  return (
    <main className="with-panel">
      <div className="page list-page">
        <h1 className="unseen">List</h1>
        <Under>
          <Filters state={state} address={address} status />
        </Under>
        <When {...fetched(loaded)} rows={14} height={40}>
          {(tickets) => <Rows tickets={tickets} address={address} />}
        </When>
      </div>
      <TicketPanel state={state} address={address} />
    </main>
  );
}
