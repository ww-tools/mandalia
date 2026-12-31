// @vitest-environment node
// What a new product starts with takes its parts from Petal, the shared library in template/vendor/petal.
import { execFileSync, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "vitest";
// @ts-expect-error: a script of the step image, without types
import { secretIn } from "../../../images/step/secrets.mjs";

const template = join(import.meta.dirname, "../../../template");

// 300 s for both that read the template: in a release it is shared from Windows and read slowly beside the Rust stages.
test("a new product has no copies of the shared parts", { timeout: 300_000 }, () => {
  // A copy without what was installed or built here, as a new product is.
  const work = mkdtempSync(join(tmpdir(), "template-"));
  try {
    cpSync(template, work, { recursive: true, filter: (path) => !/[\\/](node_modules|dist)$/.test(path) });
    const found = spawnSync(process.execPath, ["vendor/petal/design/drift.mjs"], { cwd: work, encoding: "utf8" });
    expect(found.stdout).toBe("0 findings, 0 exceptions\n");
    expect(found.status).toBe(0);
    // Also what the finder cannot see: the old places are gone, not only unused.
    // Named here to show they are gone.
    const gone = ["design", "src/ui", "src/fonts", "src/style.css", "tests/design-rules.ts", "tests/design-rules.spec.ts"]; // petal: old places, named to show they are gone
    for (const old of gone) {
      expect(existsSync(join(work, old)), old).toBe(false);
    }
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
});

test("the untouched template passes its design check", { timeout: 300_000 }, () => {
  expect(execFileSync(process.execPath, ["vendor/petal/design/check.mjs"], { cwd: template, encoding: "utf8" })).toBe("");
});

test("only a font's own notice in a library's copy may name its author", () => {
  // Put together here: written out, mandalia's own guard would hold this file back.
  const address = ["someone", "iotic.com"].join("@");
  const line = `Copyright (c) 2011, Someone (${address}), with Reserved Font Name 'X'.`;
  expect(secretIn(line, "template/vendor/petal/fonts/LICENSE-x")).toBeNull();
  for (const file of ["notes.txt", "src/fonts/LICENSE", "vendor/petal/ui/LICENSE"]) expect(secretIn(line, file), file).toBe("an email address"); // petal: old places, named to show what happens to them
  expect(secretIn(`Write to ${address}`, "vendor/petal/fonts/LICENSE-x")).toBe("an email address");
  // The same in the folder a library shares, and only there.
  expect(secretIn(line, "lib/fonts/LICENSE-x", false, ["lib"])).toBeNull();
  for (const file of ["lib/LICENSE", "lib/fonts/more/LICENSE", "lib/fonts/notes.txt"])
    expect(secretIn(line, file, false, ["lib"]), file).toBe("an email address");
});
