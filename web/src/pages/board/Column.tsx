import { type DragEvent, useState } from "react";
import type { Usual } from "../../api/shapes.ts";
import type { Status } from "../../api/types/Status.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import type { Address } from "../../data/url.ts";
import { STATUS } from "../../words/words.ts";
import { Card } from "./Card.tsx";
import type { DragControl } from "./useDrag.ts";

const FITS: Record<Status, number> = { backlog: 10, todo: 10, in_progress: 10, in_review: 10, needs_you: 10, done: 7 };

const SORTS = "mandalia sorts these and starts what it can.";

const NOTHING: Record<Status, string> = {
  backlog: "Nothing waits to be sorted or is set aside.",
  todo: "Nothing is waiting to be built.",
  in_progress: "Nothing is being built.",
  in_review: "Nothing is being checked.",
  needs_you: "Nothing needs you.",
  done: "Nothing is finished yet.",
};

interface Props {
  status: Status;
  tickets: readonly Ticket[];
  usual: Usual;
  address: Address;
  drag: DragControl;
  /** mandalia is sorting tickets shown in this column right now. */
  sorting: boolean;
  /** The one column shown on a narrow screen. */
  front: boolean;
}

/** Above which card the pointer is: a card counts until its middle. */
function cardBelow(event: DragEvent<HTMLElement>): string | null {
  for (const card of event.currentTarget.querySelectorAll<HTMLElement>("[data-key]")) {
    const box = card.getBoundingClientRect();
    if (event.clientY < box.top + box.height / 2) return card.dataset.key ?? null;
  }
  return null;
}

export function Column({ status, tickets, usual, address, drag, sorting, front }: Props) {
  const [all, setAll] = useState(false);
  const shown = all ? tickets : tickets.slice(0, FITS[status]);
  const more = tickets.length - shown.length;
  const over = drag.now.kind === "dragging" && drag.now.over?.status === status ? drag.now.over : null;
  const accepts = drag.accepts(status);
  return (
    <section
      className={`column${front ? " front" : ""}${accepts ? " accepts" : ""}${accepts && over !== null ? " over" : ""}`}
      aria-label={STATUS[status]}
      onDragOver={(event) => {
        if (!accepts) return;
        event.preventDefault();
        drag.over(status, cardBelow(event));
      }}
      onDrop={(event) => {
        event.preventDefault();
        drag.drop(tickets);
      }}>
      <h2>
        {STATUS[status]} <span className="figures">{tickets.length}</span>
      </h2>
      {tickets.length === 0 && <p className="soft small nothing">{NOTHING[status]}</p>}
      {status === "backlog" && tickets.some((t) => !t.parked) && (
        <p className="soft small sorts" aria-live="polite" data-usual={SORTS}>
          <span>{sorting ? "Sorting these now." : SORTS}</span>
        </p>
      )}
      <ul>
        {shown.map((t, i) => (
          <Card
            key={t.id}
            ticket={t}
            usual={usual}
            address={address}
            drag={drag}
            column={tickets}
            at={i}
            mark={over !== null && status !== "done" && over.before === t.key}
          />
        ))}
      </ul>
      {over !== null && status !== "done" && over.before === null && <div className="drop-here" />}
      {more > 0 && (
        <button type="button" className="words small more" onClick={() => setAll(true)}>
          {more} more
        </button>
      )}
    </section>
  );
}
