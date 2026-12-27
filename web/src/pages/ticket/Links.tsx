import { useState } from "react";
import type { Link as TicketLink } from "../../api/types/Link.ts";
import type { LinkKind } from "../../api/types/LinkKind.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { attempt, send } from "../../data/cache.ts";
import { Button } from "../../ui/Button.tsx";
import { collapsing } from "../../ui/collapse.ts";
import { Form } from "../../ui/Form.tsx";
import { Link } from "../../ui/Link.tsx";
import { Select } from "../../ui/Select.tsx";
import { LINK_IN, LINK_OUT, STATUS } from "../../words/words.ts";

function LinkRow({ ticketKey, link }: { ticketKey: string; link: TicketLink }) {
  // A link is taken away from the ticket it starts at.
  const [from, to] = link.outgoing ? [ticketKey, link.key] : [link.key, ticketKey];
  return (
    <li className="linked row-link">
      <p>
        <span className="soft small">{(link.outgoing ? LINK_OUT : LINK_IN)[link.kind]}</span>
        <br />
        <Link to={`/ticket/${link.key}`}>{link.title}</Link>
        <span className="soft small">
          {" "}
          {link.key}, {STATUS[link.status].toLowerCase()}
        </span>
      </p>
      <Button
        kind="bare"
        label={`Remove the link to ${link.key}`}
        onPress={(button) => collapsing(button, () => send("DELETE", `/tickets/${from}/links`, { to, kind: link.kind }, ["tickets"]))}>
        Remove
      </Button>
    </li>
  );
}

function AddLink({ ticketKey }: { ticketKey: string }) {
  const [kind, setKind] = useState<LinkKind>("depends_on");
  const [to, setTo] = useState("");
  const add = async (): Promise<void> => {
    const done = await attempt(send("POST", `/tickets/${ticketKey}/links`, { to: to.trim().toUpperCase(), kind }, ["tickets"]));
    if (done !== null) setTo("");
  };
  return (
    <Form className="add-row" onSend={add}>
      <Select label="Kind of link" words={LINK_OUT} value={kind} onChoose={setKind} />
      <input className="field short" aria-label="Key of the other ticket" placeholder="PDF-12" value={to} onChange={(event) => setTo(event.target.value)} />
      <button type="submit" className="button">
        Link ticket
      </button>
    </Form>
  );
}

export function Links({ ticketKey, links }: { ticketKey: string; links: readonly TicketLink[] }) {
  const [adding, setAdding] = useState(false);
  return (
    <section>
      <div className="head">
        <h2>Other tickets</h2>
        {!adding && (
          <Button kind="bare" onPress={() => setAdding(true)}>
            Link a ticket
          </Button>
        )}
      </div>
      <ul className="ruled">
        {links.map((l) => (
          <LinkRow key={`${l.kind} ${l.key} ${String(l.outgoing)}`} ticketKey={ticketKey} link={l} />
        ))}
      </ul>
      {adding && <AddLink ticketKey={ticketKey} />}
    </section>
  );
}

export function Children({ tickets }: { tickets: readonly Ticket[] }) {
  if (tickets.length === 0) return null;
  return (
    <section>
      <div className="head">
        <h2>Tickets in this group</h2>
      </div>
      <ul className="ruled">
        {tickets.map((t) => (
          <li key={t.id} className="linked row-link">
            <Link to={`/ticket/${t.key}`}>{t.title}</Link>
            <span className="soft small">{STATUS[t.status]}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}
