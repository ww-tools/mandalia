import type { MilestoneRow } from "../../api/types/MilestoneRow.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { DAY, dayOf } from "../../words/time.ts";

export interface Span {
  from: number;
  to: number;
}

export type Row =
  | { kind: "milestone"; key: string; milestone: MilestoneRow | null; span: Span | null }
  | { kind: "ticket"; key: string; ticket: Ticket; span: Span | null; due: number | null };

/** The whole of a day counts, so a due date ends at the end of it. */
function endOf(date: string): number {
  return dayOf(date).getTime() + DAY;
}

function milestoneSpan(m: MilestoneRow): Span | null {
  if (m.starts_on === null && m.due_on === null) return null;
  const to = m.due_on === null ? endOf(m.starts_on ?? "") : endOf(m.due_on);
  return { from: m.starts_on === null ? to - DAY : dayOf(m.starts_on).getTime(), to };
}

function ticketRow(t: Ticket, now: number): Row {
  const from = t.started_at ?? t.closed_at;
  const span = from === null ? null : { from: new Date(from).getTime(), to: t.closed_at === null ? now : new Date(t.closed_at).getTime() };
  return { kind: "ticket", key: t.key, ticket: t, span, due: t.due_on === null || t.status === "done" ? null : endOf(t.due_on) };
}

/** Milestones in their order, each followed by its tickets: finished and running ones by date, then the waiting ones in the order of the board. */
export function rowsOf(milestones: readonly MilestoneRow[], tickets: readonly Ticket[], now: number): Row[] {
  const begun = (t: Ticket): string => t.started_at ?? t.closed_at ?? "9999";
  const inside = (id: number | null): Row[] =>
    tickets
      .filter((t) => t.milestone_id === id && t.type !== "epic" && t.resolution !== "dropped")
      .sort((a, b) => begun(a).localeCompare(begun(b)) || a.rank - b.rank)
      .map((t) => ticketRow(t, now));
  const rows: Row[] = milestones.flatMap((m) => [{ kind: "milestone", key: `m${m.id}`, milestone: m, span: milestoneSpan(m) } satisfies Row, ...inside(m.id)]);
  const loose = inside(null);
  return loose.length === 0 ? rows : [...rows, { kind: "milestone", key: "loose", milestone: null, span: null }, ...loose];
}

/** The dates to show: everything known, never less than two weeks. */
export function rangeOf(rows: readonly Row[], now: number): Span {
  let from = now - 7 * DAY;
  let to = now + 7 * DAY;
  for (const row of rows) {
    if (row.span !== null) {
      from = Math.min(from, row.span.from);
      to = Math.max(to, row.span.to);
    }
    if (row.kind === "ticket" && row.due !== null) to = Math.max(to, row.due);
  }
  // Room at the right for the date that is written after the last bar.
  return { from: from - DAY / 2, to: to + Math.max(DAY, (to - from) * 0.07) };
}

/** Midnights to mark, about `wanted` of them, on whole days. */
export function ticksOf(range: Span, wanted: number): number[] {
  const step = Math.max(1, Math.ceil((range.to - range.from) / DAY / wanted));
  const at = new Date(range.from);
  at.setHours(24, 0, 0, 0);
  const ticks: number[] = [];
  // The last mark leaves room for its date.
  while (at.getTime() < range.to - (range.to - range.from) * 0.06) {
    ticks.push(at.getTime());
    at.setDate(at.getDate() + step);
  }
  return ticks;
}
