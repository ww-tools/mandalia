import type { MilestoneRow } from "../../api/types/MilestoneRow.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { DAY, dayOf } from "../../words/time.ts";

const HOUR = DAY / 24;

export type Zoom = "hours" | "days" | "weeks";

export const ZOOMS: Record<Zoom, string> = { hours: "Hours", days: "Days", weeks: "Weeks" };

/** How wide a day is drawn, on a wide and on a narrow chart. */
export const DAY_WIDTH: Record<Zoom, [wide: number, narrow: number]> = { hours: [960, 720], days: [110, 56], weeks: [18, 9] };

export interface Span {
  from: number;
  to: number;
}

export type Tone = "done" | "building" | "needs" | "next";

export interface Bar extends Span {
  ticket: Ticket;
  tone: Tone;
  late: boolean;
}

/** Epics and dropped tickets are on no timeline, as they count in no milestone. */
export const counts = (t: Ticket): boolean => t.type !== "epic" && (t.resolution === null || t.resolution === "done");

/** How long a point took lately, the middle of what the finished tickets took. An hour where nothing says. */
export function paceOf(tickets: readonly Ticket[]): number {
  const each = tickets
    .flatMap((t) =>
      t.status === "done" && t.started_at !== null && t.closed_at !== null ? [(Date.parse(t.closed_at) - Date.parse(t.started_at)) / (t.estimate ?? 1)] : [],
    )
    .filter((took) => took > 0)
    .sort((a, b) => a - b);
  return each[Math.floor(each.length / 2)] ?? HOUR;
}

/**
 * Where each ticket of one product lies. A finished one where it was built. An open one where it is expected: it takes
 * its size at the usual pace, comes after what it waits for, and not before the day it is due (MAND-70).
 */
export function barsOf(tickets: readonly Ticket[], now: number): Map<string, Bar> {
  const pace = paceOf(tickets);
  const open = new Map(tickets.filter(counts).map((t) => [t.key, t]));
  const bars = new Map<string, Bar>();
  const today = new Date(now).toISOString().slice(0, 10);
  const barOf = (t: Ticket, seen: ReadonlySet<string>): Bar => {
    const known = bars.get(t.key);
    if (known !== undefined) return known;
    const length = (t.estimate ?? 1) * pace;
    const started = t.started_at === null ? null : Date.parse(t.started_at);
    let bar: Bar;
    if (t.status === "done") {
      const to = Date.parse(t.closed_at ?? t.updated_at);
      bar = { ticket: t, tone: "done", late: false, from: Math.min(started ?? to, to), to };
    } else {
      // Late once the day is over here and in UTC, the days mandalia works with.
      const late = t.due_on !== null && dayOf(t.due_on).getTime() + DAY < now && t.due_on < today;
      const tone: Tone = t.status === "needs_you" ? "needs" : t.status === "in_progress" || t.status === "in_review" ? "building" : "next";
      if (started !== null && tone !== "next") bar = { ticket: t, tone, late, from: started, to: Math.max(started + length, now + length / 4) };
      else {
        let from = now;
        for (const key of t.waits_for) {
          const first = open.get(key);
          if (first !== undefined && !seen.has(key)) from = Math.max(from, barOf(first, new Set([...seen, t.key])).to);
        }
        if (t.due_on !== null) from = Math.max(from, dayOf(t.due_on).getTime());
        bar = { ticket: t, tone, late, from, to: from + length };
      }
    }
    bars.set(t.key, bar);
    return bar;
  };
  for (const t of open.values()) barOf(t, new Set());
  return bars;
}

/** The zoom that fits what is going on: the last week's work and what is still to come. */
export function zoomFor(bars: Iterable<Bar>, now: number): Zoom {
  let from = now;
  let to = now;
  let any = false;
  for (const bar of bars) {
    if (bar.tone === "done" && bar.to < now - 7 * DAY) continue;
    any = true;
    from = Math.min(from, bar.from);
    to = Math.max(to, bar.to);
  }
  if (!any) return "weeks";
  return to - from <= 1.5 * DAY ? "hours" : to - from <= 45 * DAY ? "days" : "weeks";
}

/** The ticket with all it waits for and all that waits for it, through others too. */
export function chainOf(key: string, tickets: readonly Ticket[]): Set<string> {
  const byKey = new Map(tickets.map((t) => [t.key, t]));
  const after = new Map<string, string[]>();
  for (const t of tickets) for (const first of t.waits_for) after.set(first, [...(after.get(first) ?? []), t.key]);
  const chain = new Set([key]);
  for (const next of [(k: string) => byKey.get(k)?.waits_for ?? [], (k: string) => after.get(k) ?? []]) {
    const todo = [key];
    for (let at = todo.pop(); at !== undefined; at = todo.pop())
      for (const k of next(at))
        if (!chain.has(k)) {
          chain.add(k);
          todo.push(k);
        }
  }
  return chain;
}

export interface Group {
  key: string;
  /** Null for the tickets in no milestone. */
  milestone: MilestoneRow | null;
  done: Bar[];
  /** What needs the person first, then what is late, being built, and to come. */
  open: Bar[];
  span: Span | null;
}

const urgency = (b: Bar): number => (b.tone === "needs" ? 0 : b.late ? 1 : b.tone === "building" ? 2 : 3);

/** `bars` are shown; `whole` also holds what a filter leaves out, which still says how long a milestone is. */
export function groupsOf(milestones: readonly MilestoneRow[], bars: ReadonlyMap<string, Bar>, whole = bars): Group[] {
  const all = [...bars.values()];
  const every = [...whole.values()];
  const group = (m: MilestoneRow | null): Group => {
    const own = all.filter((b) => b.ticket.milestone_id === (m?.id ?? null));
    const done = own.filter((b) => b.tone === "done").sort((a, b) => a.to - b.to);
    const open = own.filter((b) => b.tone !== "done").sort((a, b) => urgency(a) - urgency(b) || a.from - b.from || a.ticket.rank - b.ticket.rank);
    const long = every.filter((b) => b.ticket.milestone_id === (m?.id ?? null));
    const froms = long.map((b) => b.from);
    const tos = long.map((b) => b.to);
    if (m?.starts_on != null) froms.push(dayOf(m.starts_on).getTime());
    let span: Span | null = null;
    // A milestone ends on its last day, or when it was finished, or else with its last expected ticket.
    const end = m?.finished_at != null ? Date.parse(m.finished_at) : m?.due_on != null ? dayOf(m.due_on).getTime() + DAY : Math.max(...tos);
    if (Number.isFinite(end)) span = { from: Math.min(...froms, end - (m?.finished_at != null ? 0 : DAY)), to: end };
    return { key: m === null ? "loose" : `m${m.id}`, milestone: m, done, open, span };
  };
  const loose = group(null);
  return [...milestones.map(group), ...(loose.done.length + loose.open.length === 0 ? [] : [loose])];
}

export type Row =
  | { kind: "group"; key: string; group: Group; open: boolean }
  | { kind: "finished"; key: string; group: Group; open: boolean }
  | { kind: "ticket"; key: string; bar: Bar }
  /** `begun`: among the ones left out is one that is not merely to come. */
  | { kind: "more"; key: string; fold: string; count: number; open: boolean; begun: boolean };

/**
 * As many open tickets of a milestone as leave the rest of it in sight without scrolling, in a window so high with so
 * many milestone rows. The numbers are the heights the style sheet gives the rows, and what stands above them.
 */
export function roomFor(height: number, narrow: boolean, milestones: number): number {
  return narrow ? Math.max(3, Math.floor((height - 430 - 55 * milestones) / 44)) : Math.max(4, Math.floor((height - 430 - 45 * milestones) / 37));
}

/** Finished ones start folded, the one going on open. */
function startsOpen(g: Group): boolean {
  return g.milestone === null ? g.open.length > 0 : g.milestone.state === "going_on";
}

/**
 * The rows to draw. `folds` holds what the person opened or closed. Of a milestone under way the finished tickets are
 * one row, and of the open ones only `limit` show until asked, but never fewer than those in `keep`.
 */
export function rowsOf(groups: readonly Group[], folds: ReadonlyMap<string, boolean>, limit: number, keep: ReadonlySet<string>): Row[] {
  const ticket = (bar: Bar): Row => ({ kind: "ticket", key: bar.ticket.key, bar });
  return groups.flatMap((g) => {
    const kept = [...g.done, ...g.open].some((b) => keep.has(b.ticket.key));
    const open = folds.get(g.key) ?? (kept || startsOpen(g));
    const rows: Row[] = [{ kind: "group", key: g.key, group: g, open }];
    if (!open) return rows;
    if (g.milestone?.finished_at != null) return [...rows, ...[...g.done, ...g.open].map(ticket)];
    if (g.done.length > 0) {
      const key = `${g.key}-done`;
      const shown = folds.get(key) ?? (g.done.length <= 2 || g.done.some((b) => keep.has(b.ticket.key)));
      if (g.done.length > 2) rows.push({ kind: "finished", key, group: g, open: shown });
      if (shown) rows.push(...g.done.map(ticket));
    }
    const fold = `${g.key}-more`;
    const all = folds.get(fold) ?? false;
    // One more row is as long as the row that would say there is one more.
    const fits = all || g.open.length <= limit + 1;
    // What needs the person, is late or is being built comes first, but up to two places are kept for those to come.
    const later = g.open.filter((b) => urgency(b) === 3);
    const urgent = Math.min(g.open.length - later.length, limit - Math.min(2, later.length));
    const first = new Set([...g.open.slice(0, urgent), ...later.slice(0, limit - urgent)]);
    const shown = fits ? g.open : g.open.filter((b) => first.has(b) || keep.has(b.ticket.key));
    rows.push(...shown.map(ticket));
    if (g.open.length > limit + 1 && (all || shown.length < g.open.length))
      rows.push({
        kind: "more",
        key: fold,
        fold,
        count: g.open.length - shown.length,
        open: all,
        begun: g.open.some((b) => urgency(b) < 3 && !shown.includes(b)),
      });
    return rows;
  });
}

/** The marks of the axis between two times: on whole hours, days or Mondays, at least `room` pixels apart. */
export function ticksOf(range: Span, zoom: Zoom, dayWidth: number, room: number): number[] {
  const unit = zoom === "hours" ? 1 / 24 : zoom === "days" ? 1 : 7;
  let step = Math.max(1, Math.ceil(room / (unit * dayWidth)));
  // Hours that divide a day, so that each midnight is marked.
  if (zoom === "hours") step = [1, 2, 3, 4, 6, 8, 12, 24].find((s) => s >= step) ?? 24;
  const at = new Date(range.from);
  at.setHours(0, 0, 0, 0);
  if (zoom === "weeks") at.setDate(at.getDate() - ((at.getDay() + 6) % 7));
  const ticks: number[] = [];
  while (at.getTime() <= range.to) {
    if (at.getTime() >= range.from) ticks.push(at.getTime());
    if (zoom === "hours") at.setHours(at.getHours() + step);
    else at.setDate(at.getDate() + step * unit);
  }
  return ticks;
}

/** A plain date moved by whole days. */
export function movedDay(date: string, days: number): string {
  const d = new Date(`${date}T00:00:00Z`);
  d.setUTCDate(d.getUTCDate() + days);
  return d.toISOString().slice(0, 10);
}
