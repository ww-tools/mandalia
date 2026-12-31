import { useCallback, useRef, useSyncExternalStore } from "react";
import { call, Unreachable } from "../api/client.ts";
import type { Topic } from "../api/shapes.ts";
import { noticeAnswer, noticeFailure } from "./connection.ts";
import { notify } from "./notice.ts";

export type Loaded<T> = { kind: "loading" } | { kind: "ready"; data: T } | { kind: "failed"; error: Error };

interface Entry {
  value: Loaded<unknown>;
  listeners: Set<() => void>;
  fetching: boolean;
  /** Something changed since the last fetch began. */
  dirty: boolean;
  /** How often `put` changed the value: an answer asked for before such a change is old. */
  puts: number;
}

const LOADING: Loaded<never> = { kind: "loading" };
const entries = new Map<string, Entry>();

const PATHS: Record<Topic, readonly string[]> = {
  state: ["/state", "/products/", "/rules", "/views", "/github", "/phone"],
  tickets: ["/tickets", "/state", "/products/", "/reports/"],
  plan: ["/plans/", "/state", "/products/"],
  attempt: ["/tickets", "/plans/"],
};

function entry(path: string): Entry {
  const known = entries.get(path);
  if (known) return known;
  const made: Entry = { value: LOADING, listeners: new Set(), fetching: false, dirty: true, puts: 0 };
  entries.set(path, made);
  return made;
}

function publish(e: Entry, value: Loaded<unknown>): void {
  e.value = value;
  for (const listener of [...e.listeners]) listener();
}

async function load(path: string, e: Entry): Promise<void> {
  if (e.fetching) return;
  e.fetching = true;
  e.dirty = false;
  const puts = e.puts;
  try {
    const data = await call<unknown>("GET", path);
    noticeAnswer();
    if (e.puts === puts) publish(e, { kind: "ready", data });
    else e.dirty = true;
  } catch (error) {
    noticeFailure(error);
    // What is on screen stays on screen; the banner says that it may be old.
    if (e.value.kind !== "ready") publish(e, { kind: "failed", error: error instanceof Error ? error : new Error(String(error)) });
  }
  e.fetching = false;
  if (e.dirty && e.listeners.size > 0) await load(path, e);
}

function touch(match: (path: string) => boolean): void {
  for (const [path, e] of entries) {
    if (!match(path)) continue;
    e.dirty = true;
    if (e.listeners.size > 0) void load(path, e);
  }
}

export function refresh(topics: Iterable<Topic>): void {
  const prefixes = [...topics].flatMap((t) => PATHS[t]);
  touch((path) => prefixes.some((p) => path.startsWith(p)));
}

export function refreshAll(): void {
  touch(() => true);
}

/** Drops an answer that nothing shows, so that it is asked for again before it is seen. */
export function forget(path: string): void {
  if (entries.get(path)?.listeners.size === 0) entries.delete(path);
}

/** Puts an answer in place at once, before the next fetch confirms it. */
export function put<T>(path: string, change: (data: T) => T): void {
  const e = entries.get(path);
  if (e?.value.kind !== "ready") return;
  e.puts++;
  publish(e, { kind: "ready", data: change(e.value.data as T) });
}

/** The same for every answer whose path begins so. */
export function putEach<T>(prefix: string, change: (data: T) => T): void {
  for (const path of entries.keys()) if (path.startsWith(prefix)) put(path, change);
}

const idle = (): (() => void) => () => undefined;

/** `T` is what docs/api.md promises for `path`. A null path asks for nothing. */
export function useQuery<T>(path: string | null): Loaded<T> {
  const subscribe = useCallback(
    (listener: () => void) => {
      if (path === null) return idle();
      const e = entry(path);
      e.listeners.add(listener);
      if (e.dirty) void load(path, e);
      return () => e.listeners.delete(listener);
    },
    [path],
  );
  return useSyncExternalStore(subscribe, () => (path === null ? LOADING : (entry(path).value as Loaded<T>)));
}

/** Like `useQuery`, but keeps the last answer while a changed question is on its way. */
export function useSteadyQuery<T>(path: string | null): Loaded<T> {
  const now = useQuery<T>(path);
  const last = useRef<Loaded<T>>(now);
  if (now.kind !== "loading") last.current = now;
  return now.kind === "loading" ? last.current : now;
}

export function dataOf<T>(loaded: Loaded<T>): T | null {
  return loaded.kind === "ready" ? loaded.data : null;
}

/** What Petal's `When` asks about an answer. */
export function fetched<T>(loaded: Loaded<T>): { data: T | undefined; error: Error | null } {
  return { data: loaded.kind === "ready" ? loaded.data : undefined, error: loaded.kind === "failed" ? loaded.error : null };
}

/** For a form of mandalia's own: sends without loading a page, and tells the person if that is refused. */
export function sends(onSend: () => unknown): (event: { preventDefault: () => void }) => void {
  return (event) => {
    event.preventDefault();
    const work = onSend();
    if (work instanceof Promise) void attempt(work);
  };
}

/** Sends a change and fetches again what it touches. Throws when it is refused. */
export async function send<T>(method: "POST" | "PATCH" | "DELETE", path: string, body: unknown, topics: Topic[]): Promise<T> {
  try {
    const answer = await call<T>(method, path, body);
    noticeAnswer();
    return answer;
  } catch (error) {
    noticeFailure(error);
    if (error instanceof Unreachable) throw new Unreachable("That was not saved, because mandalia is not answering. Try again when it is back.");
    throw error;
  } finally {
    refresh(topics);
  }
}

/** Sends a change and tells the person if it is refused. */
export async function attempt<T>(work: Promise<T>): Promise<T | null> {
  try {
    return await work;
  } catch (error) {
    notify(error);
    return null;
  }
}

/** For tests: forget everything. */
export function clearCache(): void {
  entries.clear();
}
