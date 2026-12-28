import { useState } from "react";
import { Button, Fold, Link, Select } from "../../../../vendor/petal/ui";
import type { Link as TicketLink } from "../../api/types/Link.ts";
import type { LinkKind } from "../../api/types/LinkKind.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { send, sends } from "../../data/cache.ts";
import { go } from "../../data/url.ts";
import { LINK_IN, LINK_OUT, STATUS } from "../../words/words.ts";

function LinkRow({ ticketKey, link }: { ticketKey: string; link: TicketLink }) {
  // A link is taken away from the ticket it starts at.
  const [from, to] = link.outgoing ? [ticketKey, link.key] : [link.key, ticketKey];
  return (
    <Fold className="linked row-link" onRemove={() => send("DELETE", `/tickets/${from}/links`, { to, kind: link.kind }, ["tickets"])}>
      {(remove) => (
        <>
          <p>
            <span className="soft small">{(link.outgoing ? LINK_OUT : LINK_IN)[link.kind]}</span>
            <br />
            <Link go={go} href={`/ticket/${link.key}`}>
              {link.title}
            </Link>
            <span className="soft small">
              {" "}
              {link.key}, {STATUS[link.status].toLowerCase()}
            </span>
          </p>
          <Button kind="bare" label={`Remove the link to ${link.key}`} onPress={remove}>
            Remove
          </Button>
        </>
      )}
    </Fold>
  );
}

function AddLink({ ticketKey }: { ticketKey: string }) {
  const [kind, setKind] = useState<LinkKind>("depends_on");
  const [to, setTo] = useState("");
  const add = async (): Promise<void> => {
    await send("POST", `/tickets/${ticketKey}/links`, { to: to.trim().toUpperCase(), kind }, ["tickets"]);
    setTo("");
  };
  return (
    <form className="add-row unnamed" onSubmit={sends(add)}>
      <Select label="Kind of link" words={LINK_OUT} value={kind} onChoose={setKind} />
      <input /* petal: Field has no placeholder */
        className="field short"
        aria-label="Key of the other ticket"
        placeholder="PDF-12"
        value={to}
        onChange={(event) => setTo(event.target.value)}
      />
      <Button submit>Link ticket</Button>
    </form>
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
            <Link go={go} href={`/ticket/${t.key}`}>
              {t.title}
            </Link>
            <span className="soft small">{STATUS[t.status]}</span>
          </li>
        ))}
      </ul>
    </section>
  );
}
