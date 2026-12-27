import { type ReactNode, useEffect } from "react";
import type { State } from "../../api/shapes.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { Link } from "../../ui/Link.tsx";
import { LoadedTicket } from "./LoadedTicket.tsx";
import { NewTicket } from "./NewTicket.tsx";
import "./ticket.css";

function Panel({ name, close, more, children }: { name: string; close: string; more?: ReactNode; children: ReactNode }) {
  useEffect(() => {
    const leave = (event: KeyboardEvent): void => {
      // A list, a menu or a large picture that is open closes first.
      if (event.key === "Escape" && document.querySelector(":popover-open, dialog[open]") === null) go(close);
    };
    addEventListener("keydown", leave);
    return () => removeEventListener("keydown", leave);
  }, [close]);
  return (
    <aside className="panel" aria-label={name}>
      <div className="panel-head">
        <span className="soft">{name}</span>
        <span className="across">
          {more}
          <Link to={close} className="button bare">
            Close
          </Link>
        </span>
      </div>
      {children}
    </aside>
  );
}

/** Beside the board or the list, for as long as the address names a ticket. */
export function TicketPanel({ state, address }: { state: State; address: Address }) {
  const key = address.query.get("ticket");
  if (key === null) return null;
  const close = withQuery(address, { ticket: null });
  if (key === "new")
    return (
      <Panel name="New ticket" close={close}>
        <NewTicket state={state} address={address} />
      </Panel>
    );
  return (
    <Panel
      key={key}
      name={key}
      close={close}
      more={
        <Link to={`/ticket/${key}`} className="button bare">
          Full page
        </Link>
      }>
      <LoadedTicket ticketKey={key} state={state} layout="panel" />
    </Panel>
  );
}
