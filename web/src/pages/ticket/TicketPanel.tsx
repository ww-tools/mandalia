import { type ReactNode, useEffect } from "react";
import { Link } from "../../../../vendor/petal/ui";
import type { State } from "../../api/shapes.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { LoadedTicket } from "./LoadedTicket.tsx";
import { NewTicket } from "./NewTicket.tsx";
import { PanelToTop } from "./PanelToTop.tsx";
import "./ticket.css";

function Panel({ name, close, more, children }: { name: string; close: string; more?: ReactNode; children: ReactNode }) {
  useEffect(() => {
    const leave = (event: KeyboardEvent): void => {
      // A menu, a help text or a large picture that is open closes first. Petal's messages and its way back to
      // the top are popovers too, but of the kind that Escape leaves open.
      if (event.key === "Escape" && document.querySelector("[popover='auto']:popover-open, dialog[open]") === null) go(close);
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
          <Link go={go} href={close} className="button bare">
            Close
          </Link>
        </span>
      </div>
      {children}
      <PanelToTop />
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
      <Panel key="new" name="New ticket" close={close}>
        <NewTicket state={state} address={address} />
      </Panel>
    );
  return (
    // No key by the number: a move to another product changes it, and what is typed has to stay.
    <Panel
      name={key}
      close={close}
      more={
        <Link go={go} href={`/ticket/${key}`} className="button bare">
          Full page
        </Link>
      }>
      <LoadedTicket ticketKey={key} state={state} layout="panel" />
    </Panel>
  );
}
