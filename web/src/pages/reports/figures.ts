// The engine works the figures out (GET /reports); here they are only put into words and onto axes.
import type { Stop } from "../../api/types/Stop.ts";
import { count, listed, STEP } from "../../words/words.ts";

/** A round top for an axis, with four even steps under it. */
export function topOf(highest: number): number {
  const steps = [1, 2, 3, 5, 10, 15, 20, 25, 50, 100, 200, 250, 500, 1000];
  return (steps.find((s) => s * 4 >= highest) ?? Math.ceil(highest / 4)) * 4;
}

export const KINDS = [
  { id: "new", one: "new thing", many: "new things" },
  { id: "repair", one: "repair", many: "repairs" },
  { id: "small", one: "piece of small work", many: "pieces of small work" },
] as const;

/** Such as "2 new things and 1 repair". */
export function byKind(tickets: readonly { kind: string }[]): string {
  const parts = KINDS.map((k) => [tickets.filter((t) => t.kind === k.id).length, k] as const);
  return listed(parts.filter(([n]) => n > 0).map(([n, k]) => count(n, k.one, k.many)));
}

/** How long a ticket took, in the unit that reads best. */
export function lasted(hours: number): string {
  if (hours < 1) return `${Math.max(1, Math.round(hours * 60))} min`;
  if (hours < 36) return `${Math.round(hours)} h`;
  return count(Math.round(hours / 24), "day");
}

const TROUBLE: Record<string, string> = {
  work: "It was not right yet",
  conflict: "Another ticket changed the same places",
  environment: "The computer or the network got in the way",
  usage: "Claude’s allowance ran low",
  sign_in: "Claude was signed out",
  question: "Claude had to ask you",
};

const SENT_BACK: Record<string, string> = { check: "The checks failed", review: "The review sent it back", build: "Building did not work out" };

export function stopWords({ step, outcome }: Stop): string {
  if (step != null) return SENT_BACK[step] ?? `${STEP[step]} did not work`;
  return TROUBLE[outcome] ?? outcome;
}

export function change(now: number, before: number | null, days: number): string {
  if (before === null) return "Too new to compare with an earlier time.";
  if (now === before) return `As many as in the ${days} days before.`;
  return `${Math.abs(now - before)} ${now > before ? "more" : "fewer"} than in the ${days} days before.`;
}
