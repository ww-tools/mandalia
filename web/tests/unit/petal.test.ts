// @vitest-environment node
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";

const root = join(import.meta.dirname, "../../..");

// 300 s: in a release the folders are shared from Windows and read slowly beside the Rust stages (64 s once, 7 s here).
test("mandalia has no copies of the shared parts", { timeout: 300_000 }, () => {
  // Folder by folder: where only some of the product is at hand, as in a container, the rest is not looked for.
  const folders = ["web", "crates", "images", "template", "roles", "tools", "release", "tests"].filter((f) => existsSync(join(root, f)));
  // Started inside each: the finder lists everything below where it starts, and in a release `root` is "/",
  // where listing /proc and its like ends the finder without a word on stdout.
  const finder = join(root, "vendor/petal/design/drift.mjs");
  for (const folder of folders) {
    const found = spawnSync(process.execPath, [finder], { cwd: join(root, folder), encoding: "utf8" });
    const said = `${folder}: ${found.stderr}`;
    expect(found.stdout, said).toMatch(/^0 findings, /m);
    expect(found.status, said).toBe(0);
  }
  // Also what the finder may not see: the old places are gone, not only unused.
  for (const old of ["web/src/ui", "web/src/theme", "web/src/fonts", "web/scripts/check-colors.mjs", "tools/even-digits.mjs"]) // petal: old places, named to show they are gone
    expect(existsSync(join(root, old)), old).toBe(false);
});
