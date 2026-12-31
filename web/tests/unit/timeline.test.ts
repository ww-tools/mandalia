import { describe, expect, test } from "vitest";
import type { MilestoneRow } from "../../src/api/types/MilestoneRow.ts";
import type { Ticket } from "../../src/api/types/Ticket.ts";
import { barsOf, chainOf, groupsOf, rowsOf, zoomFor } from "../../src/pages/timeline/model.ts";

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const NOW = Date.parse("2030-03-10T12:00:00Z");
const at = (ms: number): string => new Date(NOW + ms).toISOString();
const date = (days: number): string => at(days * DAY).slice(0, 10);

function ticket(number: number, part: Partial<Ticket> = {}): Ticket {
  const t = { id: number, product_id: 1, key: `A-${number}`, type: "task", status: "todo", resolution: null, estimate: 1, rank: number, milestone_id: 1 };
  return { ...t, due_on: null, waits_for: [], started_at: null, closed_at: null, updated_at: at(0), ...part } as unknown as Ticket;
}
/** Took an hour for each of its two points. */
const done = (number: number, ago: number, part: Partial<Ticket> = {}): Ticket =>
  ticket(number, { status: "done", resolution: "done", estimate: 2, started_at: at(-ago - 2 * HOUR), closed_at: at(-ago), ...part });

const milestone = (id: number, state: MilestoneRow["state"], part: Partial<MilestoneRow> = {}): MilestoneRow =>
  ({ id, state, name: `M${id}`, starts_on: null, due_on: null, finished_at: state === "finished" ? at(-DAY) : null, ...part }) as MilestoneRow;

describe("Tests cover the expected bars, the choice of zoom, and folding.", () => {
  test("an open ticket is expected by its size, what it waits for and its day", () => {
    const bars = barsOf(
      [
        done(1, DAY),
        ticket(2, { status: "in_progress", estimate: 3, started_at: at(-HOUR) }),
        ticket(3, { waits_for: ["A-2"], estimate: 2 }),
        ticket(4, { due_on: date(3) }),
        ticket(5, { due_on: date(-2) }),
        ticket(6, { type: "epic" }),
        ticket(7, { status: "done", resolution: "dropped" }),
      ],
      NOW,
    );
    expect(bars.get("A-1")).toMatchObject({ from: NOW - DAY - 2 * HOUR, to: NOW - DAY, tone: "done" });
    expect(bars.get("A-2")).toMatchObject({ from: NOW - HOUR, to: NOW + 2 * HOUR, tone: "building" });
    expect(bars.get("A-3")).toMatchObject({ from: NOW + 2 * HOUR, to: NOW + 4 * HOUR, tone: "next", late: false });
    expect(new Date(bars.get("A-4")?.from ?? 0).getDate()).toBe(new Date(`${date(3)}T00:00:00`).getDate());
    expect(bars.get("A-5")).toMatchObject({ from: NOW, late: true });
    expect([...bars.keys()]).toHaveLength(5);
  });

  test("tickets that wait for each other in a circle do not hang it", () => {
    expect(barsOf([ticket(1, { waits_for: ["A-2"] }), ticket(2, { waits_for: ["A-1"] })], NOW).size).toBe(2);
  });

  test("the zoom fits what is going on", () => {
    const zoom = (...tickets: Ticket[]) => zoomFor(barsOf(tickets, NOW).values(), NOW);
    expect(zoom(done(1, HOUR), ticket(2))).toBe("hours");
    expect(zoom(done(1, 3 * DAY), ticket(2))).toBe("days");
    expect(zoom(done(1, HOUR), ticket(2, { due_on: date(90) }))).toBe("weeks");
    expect(zoom(done(1, 60 * DAY))).toBe("weeks");
  });

  test("finished milestones start folded, the one going on open, with its finished tickets as one row", () => {
    const tickets = [done(1, DAY, { milestone_id: 1 }), ...[2, 3, 4].map((n) => done(n, HOUR, { milestone_id: 2 }))];
    for (let n = 5; n < 18; n++) tickets.push(ticket(n, { milestone_id: 2 }));
    tickets.push(ticket(18, { milestone_id: 2, status: "needs_you", started_at: at(-HOUR) }));
    const groups = groupsOf([milestone(1, "finished"), milestone(2, "going_on"), milestone(3, "not_started")], barsOf(tickets, NOW));
    const keys = (folds: [string, boolean][] = [], keep: string[] = []) => rowsOf(groups, new Map(folds), 5, new Set(keep)).map((r) => r.key);

    // What needs the person comes first; the rest of those to come are one row.
    expect(keys()).toEqual(["m1", "m2", "m2-done", "A-18", "A-5", "A-6", "A-7", "A-8", "m2-more", "m3"]);
    expect(keys([["m1", true]])).toContain("A-1");
    expect(keys([["m2", false]])).toEqual(["m1", "m2", "m3"]);
    expect(keys([["m2-done", true]])).toContain("A-2");
    expect(keys([["m2-more", true]])).toContain("A-17");
    // A chosen ticket is in sight, wherever it is folded away.
    expect(keys([], ["A-17"])).toContain("A-17");
    expect(keys([], ["A-1"])).toContain("A-1");
    expect(keys([], ["A-3"])).toContain("A-3");
  });

  test("a filter leaves a milestone as long as it is, and few places still show what comes", () => {
    const tickets = [ticket(1, { due_on: date(9) }), ticket(2, { status: "in_progress", started_at: at(-HOUR) })];
    for (let n = 3; n < 9; n++) tickets.push(ticket(n, { status: n < 6 ? "in_progress" : "todo", started_at: n < 6 ? at(-HOUR) : null }));
    const whole = barsOf(tickets, NOW);
    const shown = new Map([...whole].filter(([key]) => key === "A-2"));
    expect(groupsOf([milestone(1, "going_on")], shown, whole)[0]?.span).toEqual(groupsOf([milestone(1, "going_on")], whole)[0]?.span);

    const rows = rowsOf(groupsOf([milestone(1, "going_on")], whole), new Map(), 3, new Set());
    expect(rows.map((r) => (r.kind === "ticket" ? r.bar.tone : r.kind))).toEqual(["group", "building", "building", "next", "more"]);
    expect(rows.at(-1)).toMatchObject({ count: 5, begun: true });
    // A late one does not crowd out what is being built.
    const late = barsOf([...tickets, ticket(20, { due_on: date(-2) }), ticket(21, { due_on: date(-2) })], NOW);
    const shown3 = rowsOf(groupsOf([milestone(1, "going_on")], late), new Map(), 3, new Set());
    expect(shown3.flatMap((r) => (r.kind === "ticket" ? [r.bar.late ? "late" : r.bar.tone] : []))).toEqual(["late", "building", "next"]);
    // With hardly any room: the most urgent one, and the next to come.
    expect(rowsOf(groupsOf([milestone(1, "going_on")], whole), new Map(), 2, new Set()).map((r) => (r.kind === "ticket" ? r.bar.tone : r.kind))).toEqual([
      "group",
      "building",
      "next",
      "more",
    ]);
  });

  test("the chain of a ticket is all it waits for and all that waits for it", () => {
    const tickets = [ticket(1), ticket(2, { waits_for: ["A-1"] }), ticket(3, { waits_for: ["A-2"] }), ticket(4, { waits_for: ["A-1"] }), ticket(5)];
    expect([...chainOf("A-2", tickets)].sort()).toEqual(["A-1", "A-2", "A-3"]);
  });
});
