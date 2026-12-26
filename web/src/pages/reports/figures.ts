import type { Day } from "../../api/types/Day.ts";

export interface Week {
  from: string;
  finished: number;
}

/** Weeks counted back from today, so that the last one is always whole. */
export function weeksOf(days: readonly Day[]): Week[] {
  const weeks: Week[] = [];
  for (let end = days.length; end > 0; end -= 7) {
    const part = days.slice(Math.max(0, end - 7), end);
    const first = part[0];
    if (first !== undefined) weeks.unshift({ from: first.day, finished: part.reduce((sum, d) => sum + d.finished, 0) });
  }
  return weeks;
}

/** Days until nothing is left at the pace of the last two weeks. Null when that pace says nothing. */
export function daysLeft(days: readonly Day[]): number | null {
  const recent = days.slice(-14);
  const left = days.at(-1)?.left ?? 0;
  const finished = recent.reduce((sum, d) => sum + d.finished, 0);
  if (left === 0 || finished === 0 || recent.length < 5) return null;
  return Math.ceil(left / (finished / recent.length));
}

/** A round top for an axis, with four even steps under it. */
export function topOf(highest: number): number {
  const steps = [1, 2, 3, 5, 10, 15, 20, 25, 50, 100, 200, 250, 500, 1000];
  return (steps.find((s) => s * 4 >= highest) ?? Math.ceil(highest / 4)) * 4;
}
