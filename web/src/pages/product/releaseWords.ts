import type { Release } from "../../api/types/Release.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { day } from "../../words/time.ts";

export type VersionState = "planned" | "being_built" | "out";

export const VERSION_STATE: Record<VersionState, string> = { planned: "Planned", being_built: "Being built", out: "Out" };

export const BUILDING: readonly Ticket["status"][] = ["in_progress", "in_review", "needs_you"];

/** What is in a version and counts: groups and dropped work are no part of what it brings. */
export const counted = (tickets: readonly Ticket[], id: number): Ticket[] =>
  tickets.filter((t) => t.release_id === id && t.type !== "epic" && t.resolution !== "dropped" && t.resolution !== "duplicate");

export function stateOf(v: Release, own: readonly Ticket[]): VersionState {
  if (v.released_at !== null) return "out";
  return own.some((t) => t.status === "done" || BUILDING.includes(t.status)) ? "being_built" : "planned";
}

/** Lowest number first. A name that is no number comes last. */
export function byNumber(a: Release, b: Release): number {
  const parts = (v: Release): number[] => (/^\d+\.\d+\.\d+$/.test(v.name) ? v.name.split(".").map(Number) : [Number.MAX_SAFE_INTEGER]);
  const [x, y] = [parts(a), parts(b)];
  return x.map((n, at) => n - (y[at] ?? 0)).find((difference) => difference !== 0) ?? 0;
}

/** The day it came out, or the one the person expects. */
export function when(v: Release): string {
  if (v.released_at !== null) return `Came out ${day(v.released_at)}`;
  return v.due_on === null ? "No day set" : `Expected ${day(v.due_on)}`;
}

/** A ticket in plain words. */
const says = (t: Ticket): string => t.plain_summary?.trim() || t.title;

const KINDS = [
  { name: "New things", of: (t: Ticket) => t.type === "story" && !repair(t) },
  { name: "Repairs", of: (t: Ticket) => repair(t) },
  { name: "Also changed", of: (t: Ticket) => t.type !== "story" && !repair(t) },
];

/** As the engine tells a repair (`planned`, in the store). */
const repair = (t: Ticket): boolean => t.type === "bug" || t.labels.includes("repairs-main");

/** The finished work of a version in plain words, by kind. */
export function news(own: readonly Ticket[]): { name: string; lines: string[] }[] {
  const done = own.filter((t) => t.status === "done");
  return KINDS.map((kind) => ({ name: kind.name, lines: [...new Set(done.filter(kind.of).map(says))] })).filter((kind) => kind.lines.length > 0);
}

/** The lines written down when it came out, for one whose tickets are not here. */
export const notesOf = (v: Release): string[] => (v.notes === "" ? [] : [...new Set(v.notes.split("\n"))]);

/** One line on what it brings: the person's words, or else the first thing that is new in it. */
export function brings(v: Release, own: readonly Ticket[]): string {
  const [first] = news(own).flatMap((kind) => kind.lines);
  return v.description || first || notesOf(v)[0] || (v.released_at === null ? "Not described yet." : "Nothing is written down for it.");
}

/** As `due` in the engine: what waits in the backlog where mandalia put it holds no version up. */
export const holds = (t: Ticket): boolean => t.status !== "backlog" || t.release_by_person;

/** What keeps a version to come from coming out, a line each. `own` are its counted tickets. */
export function holdUps(
  v: Release,
  own: readonly Ticket[],
  toCome: readonly Release[],
  tickets: readonly Ticket[],
  ownWay: boolean,
): { key: string | null; words: string }[] {
  // A lower one comes out first also when all it needs is finished: it only lacks its number.
  const earlier = toCome.filter((other) => byNumber(other, v) < 0 && counted(tickets, other.id).some(holds));
  const needed = own.filter(holds);
  const all: { key: string | null; words: string }[] = earlier.slice(0, 1).map((other) => ({ key: null, words: `${other.name} comes out first.` }));
  for (const t of needed.filter((t) => t.status !== "done")) {
    if (t.status === "needs_you") all.push({ key: t.key, words: "needs you" });
    else if (t.waits_for.length > 0) all.push({ key: t.key, words: `waits for ${t.waits_for.join(", ")}` });
    else if (t.status === "backlog") all.push({ key: t.key, words: "is in the backlog, not started" });
    else if (t.assignee === "person") all.push({ key: t.key, words: "is yours to do" });
  }
  if (own.length === 0) all.push({ key: null, words: "It has no tickets yet." });
  else if (needed.length === 0) all.push({ key: null, words: "Its tickets wait in the backlog, so there is nothing to bring out yet." });
  else if (needed.every((t) => t.status === "done")) {
    const finished = needed.length === own.length ? "All its tickets are finished." : "Everything it needs is finished.";
    const then = ownWay ? "It goes out with mandalia’s next release." : "mandalia gives the product this number once it runs with them.";
    all.push({ key: null, words: `${finished} ${then}` });
  }
  return all;
}
