// @vitest-environment node
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";

const step = join(import.meta.dirname, "../../../images/step");

test("no word of the stand-in is heard inside another", async () => {
  const { says } = await import(join(step, "scripted-words.mjs"));
  const head = readFileSync(join(step, "scripted.mjs"), "utf8").split("\nimport ")[0] ?? "";
  const words = head.match(/\b[A-Z]{3,}(-[A-Z]+)*\b/g) ?? [];
  expect(words).toContain("HANG");
  for (const said of words) expect(words.filter((w) => says(`Title\n\n${said} LIBRARY=x.`, w) && w !== "LIBRARY")).toEqual([said]);
});
