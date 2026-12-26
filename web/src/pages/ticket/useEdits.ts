import { useRef, useState } from "react";
import { Refusal } from "../../api/client.ts";
import type { Change, TicketDetail } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { put } from "../../data/cache.ts";
import { notify } from "../../data/notice.ts";
import { edit } from "../../data/tickets.ts";

/** Someone else, usually Claude, changed the ticket while the person was editing it. */
export type Conflict = { kind: "none" } | { kind: "stale"; mine: Change };

export interface Edits {
  conflict: Conflict;
  /** Grows when unsaved words should be thrown away. */
  round: number;
  /** `version` is the one the person was looking at when they began. True when it was saved. */
  save: (change: Change, version?: number) => Promise<boolean>;
  useMine: () => Promise<unknown>;
  keepTheirs: () => void;
}

export function useEdits(ticket: Ticket): Edits {
  const [conflict, setConflict] = useState<Conflict>({ kind: "none" });
  const [round, setRound] = useState(0);
  const latest = useRef(ticket);
  if (ticket.version >= latest.current.version) latest.current = ticket;
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  /** Versions that the person's own saves have moved on, so that they never conflict with themselves. */
  const own = useRef(new Map<number, number>());

  const run = async (change: Change, began: number | undefined): Promise<boolean> => {
    let version = began ?? latest.current.version;
    for (let next = own.current.get(version); next !== undefined; next = own.current.get(version)) version = next;
    try {
      const saved = await edit(ticket.key, { ...change, version });
      if (saved.version > version) own.current.set(version, saved.version);
      latest.current = saved;
      put<TicketDetail>(`/tickets/${ticket.key}`, (d) => ({ ...d, ticket: saved }));
      return true;
    } catch (error) {
      if (error instanceof Refusal && error.code === "stale") setConflict({ kind: "stale", mine: change });
      else notify(error);
      return false;
    }
  };

  const save = (change: Change, version?: number): Promise<boolean> => {
    const work = queue.current.then(() => run(change, version));
    queue.current = work;
    return work;
  };

  const settle = (): void => {
    setConflict({ kind: "none" });
    setRound((n) => n + 1);
  };

  return {
    conflict,
    round,
    save,
    useMine: async () => {
      if (conflict.kind === "stale" && (await save(conflict.mine))) settle();
    },
    keepTheirs: settle,
  };
}
