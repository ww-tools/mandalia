import { toast } from "../../../vendor/petal/ui";
import type { Change } from "../api/shapes.ts";
import type { Assignee } from "../api/types/Assignee.ts";
import type { Filter } from "../api/types/Filter.ts";
import type { Resolution } from "../api/types/Resolution.ts";
import type { Status } from "../api/types/Status.ts";
import type { Ticket } from "../api/types/Ticket.ts";
import { attempt, putEach, send } from "./cache.ts";

/** The parts of the address that narrow the tickets shown. */
export const FILTERS = [
  "product",
  "status",
  "type",
  "priority",
  "assignee",
  "label",
  "milestone",
  "release",
  "area",
  "q",
] as const satisfies readonly (keyof Filter)[];

export function ticketsPath(query: URLSearchParams, without: readonly string[] = []): string {
  const asked = new URLSearchParams();
  for (const name of FILTERS) {
    const value = query.get(name);
    if (value !== null && !without.includes(name)) asked.set(name, value);
  }
  return `/tickets?${asked.toString()}`;
}

/** The moves the engine accepts from a person. The engine decides; this only saves offering what it would refuse. */
const MOVES: Record<Assignee, Record<Status, Status[]>> = {
  claude: {
    backlog: ["todo", "done"],
    todo: ["backlog", "done"],
    in_progress: ["backlog", "todo", "done"],
    in_review: ["backlog", "todo", "done"],
    needs_you: ["backlog", "todo", "done"],
    done: ["todo"],
  },
  person: {
    backlog: ["todo", "done"],
    todo: ["backlog", "in_progress", "done"],
    in_progress: ["backlog", "todo", "in_review", "done"],
    in_review: ["backlog", "todo", "in_progress", "done"],
    needs_you: ["done"],
    done: ["todo"],
  },
};

export function movesFrom(from: Status, who: Assignee): Status[] {
  return MOVES[who][from];
}

function between(all: readonly Ticket[], moved: Ticket, before: string): number {
  const next = all.find((t) => t.key === before);
  if (next === undefined) return moved.rank;
  const lower = all.filter((t) => t.rank < next.rank && t.id !== moved.id && t.product_id === next.product_id).map((t) => t.rank);
  return (Math.max(next.rank - 2, ...lower) + next.rank) / 2;
}

interface Move {
  ticket: Ticket;
  to: Status;
  /** The ticket it is put above. Null leaves its place in the order. */
  before?: string | null;
  resolution?: Resolution;
}

/** Shows the move at once, then asks for it. A refused move goes back by itself, with the reason. */
export async function move({ ticket, to, before = null, resolution }: Move): Promise<void> {
  putEach<Ticket[]>("/tickets?", (all) => {
    const rank = before === null ? ticket.rank : between(all, ticket, before);
    return all.map((t) => (t.id === ticket.id ? { ...t, status: to, rank } : t)).sort((a, b) => a.rank - b.rank);
  });
  const body = { status: to, ...(before === null ? {} : { before }), ...(resolution === undefined ? {} : { resolution }) };
  const moved = await attempt(send<Ticket>("POST", `/tickets/${ticket.key}/move`, body, ["tickets"]));
  if (moved?.resolution === "dropped" && ticket.status !== "done")
    toast(`${ticket.key} was dropped, so it will not be built. Move it back to To do to change that.`);
}

/** The engine can only put a ticket above another, so last place takes two moves. */
export async function moveLast(ticket: Ticket, last: Ticket): Promise<void> {
  await move({ ticket, to: last.status, before: last.key });
  await move({ ticket: last, to: last.status, before: ticket.key });
}

export function edit(key: string, change: Change): Promise<Ticket> {
  return send<Ticket>("PATCH", `/tickets/${key}`, change, ["tickets"]);
}

interface BulkAnswer {
  failed: { ticket: string; message: string }[];
}

export async function bulk(keys: readonly string[], what: { edit?: Change; move?: Status }): Promise<void> {
  const answer = await attempt(send<BulkAnswer>("POST", "/tickets/bulk", { tickets: keys, ...what }, ["tickets"]));
  const failed = answer?.failed ?? [];
  if (failed.length > 0) toast(failed.map((f) => `${f.ticket}: ${f.message}`).join(" "), "problem");
}
