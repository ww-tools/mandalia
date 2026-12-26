import { useSyncExternalStore } from "react";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
export const DAY = 24 * HOUR;

const clock = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
const shortDay = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short" });
const longDay = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", year: "numeric" });

/** A date or a time is never broken over two lines. */
function whole(text: string): string {
  return text.replaceAll(" ", "\u00a0");
}

/** A plain date (2026-12-25) is that day here, not midnight in Greenwich. */
export function dayOf(text: string): Date {
  return new Date(text.length === 10 ? `${text}T00:00:00` : text);
}

export function clockTime(at: string | number): string {
  return whole(clock.format(new Date(at)));
}

export function day(at: string | number | Date): string {
  const d = typeof at === "string" ? dayOf(at) : new Date(at);
  return whole((Math.abs(d.getTime() - Date.now()) < 300 * DAY ? shortDay : longDay).format(d));
}

export function duration(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  return minutes % 60 === 0 ? `${hours} h` : `${hours} h ${minutes % 60} min`;
}

/** With seconds, for something that is watched while it runs. */
export function stopwatch(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  if (seconds < 60) return `${seconds} s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min ${seconds % 60} s`;
  return duration(ms);
}

export function ago(at: string, now: number): string {
  const ms = now - new Date(at).getTime();
  if (ms < MINUTE) return "just now";
  if (ms < HOUR) return `${Math.floor(ms / MINUTE)} min ago`;
  if (ms < DAY) return `${Math.floor(ms / HOUR)} h ago`;
  if (ms < 2 * DAY) return "yesterday";
  if (ms < 7 * DAY) return `${Math.floor(ms / DAY)} days ago`;
  return day(at);
}

export function until(at: string): string {
  const d = new Date(at);
  return d.getTime() - Date.now() < DAY ? clockTime(at) : `${day(at)}, ${clockTime(at)}`;
}

let now = Date.now();
let ticking: ReturnType<typeof setInterval> | undefined;
const watchers = new Set<() => void>();

/** The time, once a second, from one timer for the whole page. */
export function useNow(): number {
  return useSyncExternalStore(
    (listener) => {
      watchers.add(listener);
      now = Date.now();
      ticking ??= setInterval(() => {
        now = Date.now();
        for (const w of [...watchers]) w();
      }, 1000);
      return () => {
        watchers.delete(listener);
        if (watchers.size === 0) {
          clearInterval(ticking);
          ticking = undefined;
        }
      };
    },
    () => now,
  );
}

/** The time by the minute, for words such as "5 min ago" that need no second hand. */
export function useMinute(): number {
  return useSyncExternalStore(
    (listener) => {
      const timer = setInterval(listener, 15_000);
      return () => clearInterval(timer);
    },
    () => Math.floor(Date.now() / MINUTE) * MINUTE + MINUTE - 1,
  );
}
