// @vitest-environment node
// mandalia and what it makes take Petal as the package "petal", from the releases of ww-tools/petal. The npm
// registry has another package of that name.
import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "vitest";

const web = join(import.meta.dirname, "../..");
const root = join(web, "..");
const RELEASE = /^https:\/\/github\.com\/ww-tools\/petal\/releases\/download\/v(\d+\.\d+\.\d+)\/petal-\1\.tgz$/;
// Folder by folder: where only some of the product is at hand, as in a container, the rest is not looked for.
const folders = ["web", "crates", "images", "template", "roles", "tools", "release", "tests", "vendor"].filter((f) => existsSync(join(root, f)));
const copies = (cwd: string, at: readonly string[]) => spawnSync(process.execPath, [join(web, "scripts/petal-copies.mjs"), ...at], { cwd, encoding: "utf8" });

// 300 s: in a release the folders are shared from Windows and read slowly beside the Rust stages (64 s once, 7 s here).
test("mandalia has no copies of the shared parts", { timeout: 300_000 }, () => {
  // Started inside each: the finder lists everything below where it starts, and in a release `root` is "/",
  // where listing /proc and its like ends the finder without a word on stdout.
  const finder = join(web, "node_modules/petal/design/drift.mjs");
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

test("No copy of Petal is left in the repository, and a check fails when one comes back.", { timeout: 300_000 }, () => {
  const left = copies(root, folders);
  expect(left.stdout + left.stderr).toBe("");
  expect(left.status).toBe(0);
  const work = mkdtempSync(join(tmpdir(), "copy-"));
  try {
    // Where it lay, and under another name elsewhere.
    for (const at of ["vendor/petal", "template/vendor/petal", "web/src/theme"]) {
      mkdirSync(join(work, at), { recursive: true });
      for (const file of ["tokens.css", "base.css"]) writeFileSync(join(work, at, file), "");
      const found = copies(work, ["."]);
      expect(found.status, at).toBe(1);
      expect(found.stdout, at).toContain("a copy of Petal");
      rmSync(join(work, at), { recursive: true });
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  // And mandalia's check runs it. Only where the whole product is at hand: a container has no `check`.
  if (existsSync(join(root, "check"))) expect(readFileSync(join(root, "check"), "utf8")).toContain("stage copies node web/scripts/petal-copies.mjs .");
});

test("package.json and the lock file never name the npm registry's package petal.", () => {
  const named: string[] = [];
  for (const folder of [".", "web", "template"]) {
    const read = (file: string) => (existsSync(join(root, folder, file)) ? JSON.parse(readFileSync(join(root, folder, file), "utf8")) : {});
    const manifest = read("package.json");
    const locked = Object.entries((read("package-lock.json").packages ?? {}) as Record<string, { resolved?: string; dependencies?: Record<string, string> }>);
    const addresses = [
      manifest.dependencies?.petal,
      manifest.devDependencies?.petal,
      ...locked.flatMap(([at, entry]) => [at.endsWith("node_modules/petal") ? (entry.resolved ?? "none") : undefined, entry.dependencies?.petal]),
    ].filter((address) => address !== undefined);
    for (const address of addresses) expect(address, folder).toMatch(RELEASE);
    if (addresses.length > 0) named.push(folder);
  }
  // mandalia's pages and the template have it: a test that finds nothing proves nothing.
  expect(named).toEqual(["web", "template"]);
});
