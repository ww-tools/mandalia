// @vitest-environment node
// What a new product starts with takes its parts from Petal, the package "petal".
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { chromium } from "@playwright/test";
import { expect, test } from "vitest";
// @ts-expect-error: a script of the step image, without types
import { secretIn } from "../../../images/step/secrets.mjs";

const web = join(import.meta.dirname, "../..");
const template = join(web, "../template");

// 300 s for both that read the template: in a release it is shared from Windows and read slowly beside the Rust stages.
test("A new product from the template has petal in package.json at the GitHub release address, no vendor folder, and passes its first checks without network.", {
  timeout: 300_000,
}, () => {
  // As a new product is: without what was installed or built here, with its name, and with a picture of its own.
  const work = mkdtempSync(join(tmpdir(), "template-"));
  try {
    cpSync(template, work, { recursive: true, filter: (path) => !/[\\/](node_modules|dist)$/.test(path) });
    for (const file of ["package.json", "package-lock.json", "index.html", "src/App.tsx", "mandalia.json"])
      writeFileSync(join(work, file), readFileSync(join(work, file), "utf8").replaceAll("PRODUCT_NAME", "Shelf"));
    mkdirSync(join(work, "public"), { recursive: true });
    // Drawn as the engine draws one (crates/domain/src/icon.rs).
    const picture =
      '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" aria-hidden="true"><!-- design: a tab\'s picture cannot read the variables --><circle cx="32" cy="32" r="28" fill="#f3a3ba"/></svg>\n';
    writeFileSync(join(work, "public/icon.svg"), picture);

    const { dependencies } = JSON.parse(readFileSync(join(work, "package.json"), "utf8"));
    expect(dependencies.petal).toMatch(/^https:\/\/github\.com\/ww-tools\/petal\/releases\/download\/v(\d+\.\d+\.\d+)\/petal-\1\.tgz$/);
    expect(existsSync(join(work, "vendor"))).toBe(false);
    // The packages mandalia's pages have, so that nothing is fetched: Petal at the very same address.
    expect(JSON.parse(readFileSync(join(web, "package.json"), "utf8")).dependencies.petal).toBe(dependencies.petal);
    symlinkSync(join(web, "node_modules"), join(work, "node_modules"), "junction");

    const { checks, libraries } = JSON.parse(readFileSync(join(work, "mandalia.json"), "utf8"));
    expect(libraries).toBeUndefined();
    const env = {
      ...process.env,
      PATH: `${join(work, "node_modules/.bin")}${delimiter}${process.env.PATH}`,
      npm_config_offline: "true",
      VITEST: "",
      NODE_ENV: "",
    };
    for (const check of checks as { name: string; run: string }[]) {
      // The browser is not in every place these tests run; a step has it.
      if (check.run === "playwright test" && !existsSync(chromium.executablePath())) continue;
      const ran = spawnSync(check.run, { cwd: work, shell: true, encoding: "utf8", env });
      expect(ran.status, `${check.name}: ${ran.stdout}${ran.stderr}`).toBe(0);
    }
    // Also what the finder cannot see: the old places are gone, not only unused.
    const found = spawnSync(process.execPath, [join(web, "node_modules/petal/design/drift.mjs")], { cwd: work, encoding: "utf8" });
    expect(found.stdout).toBe("0 findings, 0 exceptions\n");
    // Named here to show they are gone.
    const gone = ["design", "src/ui", "src/fonts", "src/style.css", "tests/design-rules.ts", "tests/design-rules.spec.ts"]; // petal: old places, named to show they are gone
    for (const old of gone) expect(existsSync(join(work, old)), old).toBe(false);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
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
