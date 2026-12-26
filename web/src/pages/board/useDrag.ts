import { useState } from "react";
import type { Status } from "../../api/types/Status.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { move, moveLast, movesFrom } from "../../data/tickets.ts";

export type Drag = { kind: "idle" } | { kind: "dragging"; ticket: Ticket; over: { status: Status; before: string | null } | null };

export interface DragControl {
  now: Drag;
  start: (ticket: Ticket) => void;
  over: (status: Status, before: string | null) => void;
  end: () => void;
  drop: (column: readonly Ticket[]) => void;
  accepts: (status: Status) => boolean;
}

/** Finished tickets are ordered by when they were finished, so they keep no place of their own. */
function keepsOrder(status: Status): boolean {
  return status !== "done";
}

export function useDrag(): DragControl {
  const [now, setNow] = useState<Drag>({ kind: "idle" });
  const accepts = (status: Status): boolean => {
    if (now.kind === "idle") return false;
    const { ticket } = now;
    return ticket.status === status ? keepsOrder(status) : movesFrom(ticket.status, ticket.assignee).includes(status);
  };
  return {
    now,
    accepts,
    start: (ticket) => setNow({ kind: "dragging", ticket, over: null }),
    over: (status, before) => {
      if (now.kind === "idle" || (now.over?.status === status && now.over.before === before)) return;
      setNow({ ...now, over: { status, before } });
    },
    end: () => setNow({ kind: "idle" }),
    drop: (column) => {
      setNow({ kind: "idle" });
      if (now.kind === "idle" || now.over === null || !accepts(now.over.status)) return;
      const { ticket, over } = now;
      if (over.before === ticket.key) return;
      const last = column.filter((t) => t.id !== ticket.id).at(-1);
      if (over.before !== null || !keepsOrder(over.status) || last === undefined)
        void move({ ticket, to: over.status, before: keepsOrder(over.status) ? over.before : null });
      else void moveLast(ticket, last);
    },
  };
}
