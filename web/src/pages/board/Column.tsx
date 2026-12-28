import { useState } from "react";
import { Button } from "../../../../vendor/petal/ui";
import type { Usual } from "../../api/shapes.ts";
import type { Status } from "../../api/types/Status.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import type { Address } from "../../data/url.ts";
import { Card } from "./Card.tsx";
import type { DragControl } from "./useDrag.ts";

const FITS: Record<Status, number> = { backlog: 10, todo: 10, in_progress: 10, in_review: 10, needs_you: 10, done: 7 };

const SORTS = "mandalia sorts these and starts what it can.";

interface Props {
  status: Status;
  tickets: readonly Ticket[];
  usual: Usual;
  address: Address;
  drag: DragControl;
  /** mandalia is sorting tickets shown in this column right now. */
  sorting: boolean;
}

/** What one column of the board holds. BoardPage listens for what is dropped on the column. */
export function Column({ status, tickets, usual, address, drag, sorting }: Props) {
  const [all, setAll] = useState(false);
  const shown = all ? tickets : tickets.slice(0, FITS[status]);
  const more = tickets.length - shown.length;
  const over = drag.now.kind === "dragging" && drag.now.over?.status === status ? drag.now.over : null;
  const accepts = drag.accepts(status);
  return (
    <div className={`lane${accepts ? " accepts" : ""}${accepts && over !== null ? " over" : ""}`} data-status={status}>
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
        <p className="show-more">
          <Button kind="bare" onPress={() => setAll(true)}>
            {more} more
          </Button>
        </p>
      )}
    </div>
  );
}
