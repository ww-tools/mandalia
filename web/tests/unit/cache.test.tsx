import { renderHook, waitFor } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { dataOf, put, refreshAll, useQuery } from "../../src/data/cache.ts";

/** A choice shows at once; a fetch that was already under way knows nothing of it. */
test("an answer asked for before a change does not undo it", async () => {
  const answers: ((color: string) => void)[] = [];
  vi.stubGlobal("fetch", () => new Promise((done) => answers.push((color) => done(Response.json({ color })))));
  const seen: (string | undefined)[] = [];
  renderHook(() => seen.push(dataOf(useQuery<{ color: string }>("/state"))?.color));
  answers[0]?.("plum");
  await waitFor(() => expect(seen.at(-1)).toBe("plum"));

  refreshAll();
  put<{ color: string }>("/state", () => ({ color: "moss" }));
  answers[1]?.("plum");
  await waitFor(() => expect(answers).toHaveLength(3));
  expect(seen.at(-1)).toBe("moss");
  answers[2]?.("moss");
  await waitFor(() => expect(seen.at(-1)).toBe("moss"));
  vi.unstubAllGlobals();
});
