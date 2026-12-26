import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { clearCache, useQuery } from "../../src/data/cache.ts";
import { connection } from "../../src/data/connection.ts";
import { listen } from "../../src/data/stream.ts";

class FakeSource {
  static all: FakeSource[] = [];
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: string }) => void) | null = null;
  onerror: (() => void) | null = null;
  constructor() {
    FakeSource.all.push(this);
  }
  close(): void {}
}

const asked: string[] = [];
let up = true;
let stop = (): void => undefined;

function newest(): FakeSource {
  const source = FakeSource.all.at(-1);
  if (source === undefined) throw new Error("Nothing listens.");
  return source;
}

beforeEach(() => {
  vi.useFakeTimers();
  FakeSource.all = [];
  asked.length = 0;
  up = true;
  clearCache();
  vi.stubGlobal("EventSource", FakeSource);
  vi.stubGlobal("fetch", (url: string) => {
    asked.push(url.replace("/api/v1", ""));
    return up ? Promise.resolve(new Response("[]")) : Promise.reject(new TypeError("refused"));
  });
  stop = listen();
});

afterEach(() => {
  stop();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("what changed while the stream was down is fetched when it is back", async () => {
  renderHook(() => useQuery("/tickets?"));
  newest().onopen?.();
  await vi.advanceTimersByTimeAsync(0);
  up = false;
  newest().onerror?.();
  await vi.advanceTimersByTimeAsync(0);
  expect(connection.get().kind).toBe("lost");

  await vi.advanceTimersByTimeAsync(1000);
  expect(FakeSource.all).toHaveLength(2);
  newest().onerror?.();
  await vi.advanceTimersByTimeAsync(1500);
  expect(FakeSource.all, "the second wait is longer").toHaveLength(2);
  await vi.advanceTimersByTimeAsync(500);

  up = true;
  asked.length = 0;
  newest().onopen?.();
  await vi.advanceTimersByTimeAsync(0);
  expect(asked).toEqual(["/tickets?"]);
  expect(connection.get().kind).toBe("ok");
});

test("a burst of messages is one fetch", async () => {
  renderHook(() => useQuery("/tickets?"));
  await vi.advanceTimersByTimeAsync(0);
  asked.length = 0;
  for (let i = 0; i < 40; i++) newest().onmessage?.({ data: '{"topic":"tickets","product":1,"id":null}' });
  await vi.advanceTimersByTimeAsync(300);
  expect(asked).toEqual(["/tickets?"]);
});
