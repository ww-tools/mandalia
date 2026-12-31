// The figures of the reports page over the made-up tickets, counted as crates/store/src/system.rs
// counts them. What made-up tickets cannot show (tries, what stopped them, Claude's time) is made up.
import type { Report } from "../../src/api/types/Report.ts";
import type { Ticket } from "../../src/api/types/Ticket.ts";
import type { World } from "./fixtures.ts";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

/** The time of a day this computer's own zone begins, or the hour. Weeks begin on Monday. */
function begin(at: number, unit: string): Date {
  const d = new Date(at);
  if (unit === "hour") d.setMinutes(0, 0, 0);
  else d.setHours(0, 0, 0, 0);
  if (unit === "week") d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
  return d;
}

function next(d: Date, unit: string, back = false): Date {
  const n = new Date(d);
  const way = back ? -1 : 1;
  if (unit === "hour") n.setTime(n.getTime() + way * HOUR);
  else n.setDate(n.getDate() + way * (unit === "week" ? 7 : 1));
  return n;
}

const dayName = (at: number): string => new Date(at - new Date(at).getTimezoneOffset() * 60_000).toISOString().slice(0, 10);

/** `share` of the way through `values`, which are in order. */
function percentile(values: readonly number[], share: number): number | null {
  if (values.length === 0) return null;
  const at = (values.length - 1) * share;
  const low = values[Math.floor(at)] ?? 0;
  return low + ((values[Math.ceil(at)] ?? low) - low) * (at - Math.floor(at));
}

const doneAt = (t: Ticket): number | null => (t.status === "done" && t.resolution === "done" && t.closed_at !== null ? Date.parse(t.closed_at) : null);
const hoursOf = (t: Ticket): number => (Date.parse(t.closed_at ?? "") - Date.parse(t.started_at ?? "")) / HOUR;
const CLAUDE: Record<number, number> = { 1: 5.5 * 3600, 2: 2.25 * 3600, 3: 40 * 60 };

export function report(world: World, product: number | null, milestone: number, days: number): Report {
  const now = Date.now();
  const every = world.tickets.filter((t) => t.type !== "epic");
  const mine = every.filter((t) => (product === null || t.product_id === product) && (milestone === 0 || t.milestone_id === milestone));
  const today = begin(now, "day");
  const since = new Date(today).setDate(today.getDate() - (days - 1));
  const earlier = new Date(today).setDate(today.getDate() - (2 * days - 1));
  const first = mine.length === 0 ? null : Math.min(...mine.map((t) => Date.parse(t.created_at)));
  const finished = (list: readonly Ticket[], from: number, to = Number.POSITIVE_INFINITY): Ticket[] =>
    list.filter((t) => (doneAt(t) ?? -1) >= from && (doneAt(t) ?? -1) < to).sort((a, b) => (doneAt(a) ?? 0) - (doneAt(b) ?? 0));
  const done = finished(mine, since);
  const unit = first === null ? "day" : now - first < 4 * DAY ? "hour" : now - first >= 60 * DAY ? "week" : "day";

  const over: Report["over"] = [];
  if (first !== null)
    for (let g = next(begin(first, unit), unit, true); g.getTime() <= now; g = next(g, unit)) {
      const end = Math.min(next(g, unit).getTime(), now);
      const gone = (t: Ticket): boolean => t.status === "done" && t.resolution !== "done" && Date.parse(t.closed_at ?? "") <= end;
      over.push({
        at: g.toISOString(),
        known: mine.filter((t) => Date.parse(t.created_at) <= end && !gone(t)).length,
        finished: mine.filter((t) => (doneAt(t) ?? Number.POSITIVE_INFINITY) <= end).length,
      });
    }

  const list: Report["days"] = [];
  const from = Math.max(since, Math.min(begin(first ?? now, "day").getTime(), new Date(today).setDate(today.getDate() - 6)));
  for (let g = new Date(from); g.getTime() <= now; g = next(g, "day"))
    list.push({
      day: dayName(g.getTime()),
      tickets: finished(done, g.getTime(), next(g, "day").getTime()).map((t) => ({
        key: t.key,
        title: t.title,
        kind: t.type === "story" ? "new" : t.type === "bug" ? "repair" : "small",
      })),
    });

  const took = done
    .filter((t) => t.started_at !== null && hoursOf(t) >= 0)
    .map((t) => ({ key: t.key, title: t.title, hours: hoursOf(t) }))
    .sort((a, b) => a.hours - b.hours);
  const rest = mine.filter((t) => t.status !== "done" && !(t.status === "backlog" && t.parked)).length;
  const recent = finished(mine, now - 14 * DAY).length;
  const age = first === null ? 0 : (now - first) / DAY;
  const open = mine.filter((t) => t.status !== "done");
  const areas = world.areas.filter((a) => a.product_id === product);
  const inNone = open.filter((t) => !areas.some((a) => a.id === t.component_id)).length;

  return {
    finished: done.length,
    before: first !== null && first < earlier ? finished(mine, earlier, since).length : null,
    building: mine.filter((t) => t.status === "in_progress" || t.status === "in_review").length,
    waits: mine.filter((t) => t.status === "needs_you").length,
    rest,
    days_left: rest > 0 && recent >= 3 && age >= 2 ? Math.ceil((rest * Math.min(age, 14)) / recent) : null,
    unit,
    over,
    days: list,
    took,
    middle: percentile(
      took.map((t) => t.hours),
      0.5,
    ),
    slow: percentile(
      took.map((t) => t.hours),
      0.9,
    ),
    passed: Math.max(0, done.length - Math.ceil(done.length / 5)),
    tried: done.length,
    stops:
      done.length === 0
        ? []
        : [
            { step: "check", outcome: "work", tickets: Math.ceil(done.length / 4) },
            { step: "review", outcome: "work", tickets: Math.ceil(done.length / 8) },
            { step: null, outcome: "environment", tickets: 1 },
          ],
    areas:
      product === null
        ? []
        : [...areas.map((a) => ({ id: a.id, name: a.name, open: open.filter((t) => t.component_id === a.id).length })), { id: null, name: "", open: inNone }]
            .filter((a) => a.open > 0)
            .sort((a, b) => b.open - a.open),
    milestones:
      product === null
        ? []
        : world.milestones
            .filter((m) => m.product_id === product)
            .sort((a, b) => a.position - b.position)
            .map((m) => ({ id: m.id, name: m.name, open: open.filter((t) => t.milestone_id === m.id).length }))
            .filter((m) => m.open > 0),
    products: world.state.products
      .flatMap((p) => {
        const own = every.filter((t) => t.product_id === p.id);
        if (own.length === 0) return [];
        const closed = finished(own, since);
        return {
          key: p.key,
          name: p.name,
          finished: closed.length,
          open: own.filter((t) => t.status !== "done").length,
          waits: own.filter((t) => t.status === "needs_you").length,
          middle: percentile(
            closed
              .map(hoursOf)
              .filter((h) => h >= 0)
              .sort((a, b) => a - b),
            0.5,
          ),
          seconds: CLAUDE[p.id] ?? 0,
        };
      })
      .sort((a, b) => a.name.localeCompare(b.name)),
  };
}

/** Makes a product's work `days` old, with `more` finished tickets spread over that time. */
export function history(world: World, key: string, days: number, more: number): void {
  const id = world.state.products.find((p) => p.key === key)?.id;
  const own = world.tickets.filter((t) => t.product_id === id);
  const now = Date.now();
  const oldest = now - Math.min(...own.map((t) => Date.parse(t.created_at)));
  const scaled = (at: string | null): string | null => (at === null ? null : new Date(now - ((now - Date.parse(at)) * days * DAY) / oldest).toISOString());
  world.tickets = world.tickets.map((t) =>
    t.product_id === id ? { ...t, created_at: scaled(t.created_at) ?? t.created_at, started_at: scaled(t.started_at), closed_at: scaled(t.closed_at) } : t,
  );
  const like = own.find((t) => t.resolution === "done");
  if (like === undefined) return;
  const highest = Math.max(...own.map((t) => Number(t.key.split("-")[1])));
  for (let n = 1; n <= more; n++) {
    const closed = now - ((n - 0.5) / more) * (days - 2) * DAY;
    world.tickets.push({
      ...like,
      id: like.id + 1000 + n,
      number: highest + n,
      key: `${key}-${highest + n}`,
      title: `Earlier change ${n}`,
      type: n % 5 === 0 ? "bug" : n % 3 === 0 ? "task" : "story",
      created_at: new Date(now - days * DAY + (more - n) * HOUR).toISOString(),
      started_at: new Date(closed - (((n * 7) % 11) + 1) * (n % 9 === 0 ? 9 : 1) * HOUR).toISOString(),
      closed_at: new Date(closed).toISOString(),
    });
  }
}
