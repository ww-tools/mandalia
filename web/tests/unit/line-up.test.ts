import { expect, test } from "vitest";
import type { Release } from "../../src/api/types/Release.ts";
import { lineUp } from "../../src/pages/product/releaseWords.ts";

const version = (name: string, out: boolean): Release => ({
  id: 1,
  product_id: 1,
  name,
  description: "",
  notes: "",
  released_at: out ? "2026-12-01T00:00:00Z" : null,
  due_on: null,
  tickets: 0,
});

/** The names in each group, for versions written as "0.1.0 out" or "0.2.0". */
function groups(...all: string[]): Record<string, string[]> {
  const line = lineUp(all.map((one) => version(one.replace(" out", ""), one.endsWith(" out"))));
  const names = (list: readonly Release[]): string[] => list.map((v) => v.name);
  return { inUse: names(line.inUse === undefined ? [] : [line.inUse]), toCome: names(line.toCome), passed: names(line.passed), before: names(line.before) };
}

test("only a number above the newest one that is out is to come, as in the engine", () => {
  expect(groups("0.5.0", "0.3.0", "0.10.0", "0.4.0 out", "0.2.0 out")).toEqual({
    inUse: ["0.4.0"],
    toCome: ["0.5.0", "0.10.0"],
    passed: ["0.3.0"],
    before: ["0.2.0"],
  });
  expect(groups("0.2.0", "0.1.0")).toEqual({ inUse: [], toCome: ["0.1.0", "0.2.0"], passed: [], before: [] });
});

test("a name that is no number never comes out and is never the one in use, and a short number counts", () => {
  expect(groups("Later", "Spring out", "v0.3", "0.2 out")).toEqual({ inUse: ["0.2"], toCome: ["v0.3"], passed: ["Later"], before: ["Spring"] });
});
