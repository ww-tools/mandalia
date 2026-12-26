import type { State } from "../../api/shapes.ts";
import { Link } from "../../ui/Link.tsx";
import { LoadedTicket } from "./LoadedTicket.tsx";
import "./ticket.css";

export function TicketPage({ ticketKey, state }: { ticketKey: string; state: State }) {
  const product = state.products.find((p) => ticketKey.startsWith(`${p.key}-`));
  return (
    <main className="page ticket-page">
      <p className="soft">
        {ticketKey}
        {product !== undefined && (
          <>
            , in <Link to={`/board?product=${product.key}`}>{product.name}</Link>
          </>
        )}
      </p>
      <LoadedTicket ticketKey={ticketKey} state={state} layout="page" />
    </main>
  );
}
