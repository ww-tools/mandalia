import type { Ticket } from "../../api/types/Ticket.ts";
import { keysOf, PRIORITY, STATUS, type Words } from "../../words/words.ts";

export const COLUMNS = {
  key: "Ticket",
  title: "Title",
  status: "Status",
  priority: "Priority",
  who: "Who",
  type: "Kind",
  size: "Size",
  due: "Due",
  changed: "Changed",
} as const;

/** The title takes what is left. */
export const WIDTHS: Partial<Record<ColumnName, string>> = {
  key: "5.5rem",
  status: "7rem",
  priority: "8rem",
  who: "5rem",
  type: "6rem",
  size: "4rem",
  due: "5.5rem",
  changed: "7.5rem",
};

export type ColumnName = keyof typeof COLUMNS;

function place<K extends string>(words: Words<K>, value: K): number {
  return keysOf(words).indexOf(value);
}

const BY: Record<ColumnName, (a: Ticket, b: Ticket) => number> = {
  key: (a, b) => a.product_id - b.product_id || a.number - b.number,
  title: (a, b) => a.title.localeCompare(b.title),
  status: (a, b) => place(STATUS, a.status) - place(STATUS, b.status),
  priority: (a, b) => place(PRIORITY, a.priority) - place(PRIORITY, b.priority),
  who: (a, b) => a.assignee.localeCompare(b.assignee),
  type: (a, b) => a.type.localeCompare(b.type),
  size: (a, b) => (a.estimate ?? 0) - (b.estimate ?? 0),
  due: (a, b) => (a.due_on ?? "9999").localeCompare(b.due_on ?? "9999"),
  changed: (a, b) => b.updated_at.localeCompare(a.updated_at),
};

function isColumn(name: string): name is ColumnName {
  return Object.hasOwn(COLUMNS, name);
}

/** `sort` is a column, with "-" in front for the other way round. Without one: open tickets in the order of the board, then finished ones. */
export function sorted(tickets: readonly Ticket[], sort: string | null): Ticket[] {
  const name = (sort ?? "").replace(/^-/, "");
  if (!isColumn(name)) return [...tickets].sort((a, b) => Number(a.status === "done") - Number(b.status === "done"));
  const way = sort?.startsWith("-") === true ? -1 : 1;
  return [...tickets].sort((a, b) => way * BY[name](a, b) || a.rank - b.rank);
}
