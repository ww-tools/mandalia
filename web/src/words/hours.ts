// The chosen work hours in words.
import type { Hours } from "../api/types/Hours.ts";

export const DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"] as const;
export const HOURS = Array.from({ length: 24 }, (_, hour) => hour);

const clock = new Intl.DateTimeFormat(undefined, { hour: "numeric", timeZone: "UTC" });
// "10 PM" says an hour; where the clock has 24, "22" alone does not.
const whole = clock.resolvedOptions().hour12 === true;
const full = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit", timeZone: "UTC" });
const list = new Intl.ListFormat("en");

export function hourName(hour: number): string {
  const at = Date.UTC(2026, 0, 1, hour % 24);
  return (whole ? clock : full).format(at).replaceAll(" ", "\u00a0");
}

function ending(hour: number): string {
  return hour % 24 === 0 ? "midnight" : hourName(hour);
}

/** "from 10 PM to 8 AM". `round` joins the end of a day to its start, which holds when every day is alike. */
function spans(hours: readonly number[], round: boolean): string {
  if (hours.length === 24) return "all day";
  const runs: [number, number][] = [];
  for (const h of [...hours].sort((a, b) => a - b)) {
    const last = runs.at(-1);
    if (last && last[1] === h) last[1] = h + 1;
    else runs.push([h, h + 1]);
  }
  const [first, last] = [runs[0], runs.at(-1)];
  if (round && runs.length > 1 && first && last && first[0] === 0 && last[1] === 24) {
    last[1] = first[1];
    runs.shift();
  }
  return list.format(runs.map(([from, to]) => `from ${from === 0 ? "midnight" : hourName(from)} to ${ending(to)}`));
}

function dayNames(days: readonly number[]): string {
  if (days.length === 7) return "every day";
  const [from = 0, to = 0] = [days[0], days.at(-1)];
  if (days.length > 2 && to - from === days.length - 1) return `${DAYS[from]} to ${DAYS[to]}`;
  return list.format(days.map((d) => DAYS[d] ?? ""));
}

export function sentence(name: string, hours: Hours): string {
  if (hours.when === "any") return `${name}: at any time.`;
  if (hours.when === "never") return `${name}: never.`;
  // Days with the same hours are said together.
  const alike = new Map<string, number[]>();
  hours.days.forEach((chosen, day) => {
    const key = [...chosen].sort((a, b) => a - b).join();
    if (key !== "") alike.set(key, [...(alike.get(key) ?? []), day]);
  });
  if (alike.size === 0) return `${name}: no hour is chosen yet, so never.`;
  const parts = [...alike].map(([key, days]) => `${dayNames(days)} ${spans(key.split(",").map(Number), days.length === 7)}`);
  return `${name}: ${parts.join("; ")}.`;
}
