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

/** As `Number::parse` in the engine: "0.2.0", also written "v0.2" or "0.2". */
function numberOf(v: Release): number[] | null {
  const parts = /^v?(\d{1,9})\.(\d{1,9})(?:\.(\d{1,9}))?$/.exec(v.name.trim());
  return parts === null ? null : [Number(parts[1]), Number(parts[2]), Number(parts[3] ?? 0)];
}

/** Lowest number first. A name that is no number comes last. */
export function byNumber(a: Release, b: Release): number {
  const [x, y] = [numberOf(a), numberOf(b)];
  if (x === null || y === null) return Number(x === null) - Number(y === null);
  return x.map((n, at) => n - (y[at] ?? 0)).find((difference) => difference !== 0) ?? 0;
}

export interface LineUp {
  /** The one with the highest number that is out. */
  inUse: Release | undefined;
  /** Those that can still come out, the next one first. */
  toCome: Release[];
  /** Neither out nor able to come out: a higher number is out already, or the name is no number. */
  passed: Release[];
  /** The others that are out, the newest first. */
  before: Release[];
}

/** Where each version stands, as `latest` and `open` in the engine tell it. Every page asks here. */
export function lineUp(releases: readonly Release[]): LineUp {
  const sorted = [...releases].sort(byNumber);
  const out = sorted.filter((v) => v.released_at !== null);
  const [inUse, ...before] = [...out.filter((v) => numberOf(v) !== null).reverse(), ...out.filter((v) => numberOf(v) === null)];
  const after = inUse !== undefined && numberOf(inUse) !== null ? inUse : null;
  const comes = (v: Release): boolean => numberOf(v) !== null && (after === null || byNumber(v, after) > 0);
  const open = sorted.filter((v) => v.released_at === null);
  return { inUse, toCome: open.filter(comes), passed: open.filter((v) => !comes(v)), before };
}

/** Why one that was passed over does not come out, and what to do about it. */
export function whyPassed(v: Release, inUse: Release | undefined, own: readonly Ticket[]): string {
  const numbered = numberOf(v) !== null;
  const why = numbered && inUse !== undefined ? `${inUse.name} is out, so ${v.name} no longer comes out.` : `${v.name} is no number, so it does not come out.`;
  const number = numbered ? "raise its number" : "give it a number";
  return own.length > 0 ? `${why} Move its tickets to a later version, or ${number}.` : `${why} To use it after all, ${number}.`;
}

/** The state of one that was passed over. */
export const passedState = (v: Release): string => (numberOf(v) === null ? "No number" : "Passed over");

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
