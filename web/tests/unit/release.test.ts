// @vitest-environment node
// A release runs `check` in a fresh clone: web's packages are then only in the Docker volume mandalia-web-modules,
// and web/node_modules on the computer is missing or empty. A sealed step has them on disk and no Docker, so what
// the computer itself runs in a release is tried here as the release has it: without web/.
import { spawn, spawnSync } from "node:child_process";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { pathToFileURL } from "node:url";
import { expect, test } from "vitest";

const web = join(import.meta.dirname, "../..");
const root = join(web, "..");
const IMAGE = "node:26-trixie-slim";

const freePort = () =>
  new Promise<number>((yes, no) => {
    const s = createServer()
      .on("error", no)
      .listen(0, "127.0.0.1", () => {
        const { port } = s.address() as { port: number };
        s.close(() => yes(port));
      });
  });

test("The scenario of Petal's themes runs where web's packages are only in the Docker volume.", { timeout: 120_000 }, async () => {
  const work = mkdtempSync(join(tmpdir(), "release-"));
  const port = await freePort();
  const mock = spawn(process.execPath, ["tests/mock/server.ts"], { cwd: web, env: { ...process.env, PORT: String(port) }, stdio: "ignore" });
  try {
    // release/common.mjs needs images/step/secrets.mjs. No web/ beside them.
    for (const folder of ["tests", "release", "images"]) cpSync(join(root, folder), join(work, folder), { recursive: true });
    // Stands in for docker: the volume's packages are the real web/'s, and the container's program runs there.
    mkdirSync(join(work, "bin"));
    writeFileSync(
      join(work, "bin/docker"),
      `#!/bin/sh\nwhile [ $# -gt 0 ] && [ "$1" != ${IMAGE} ]; do shift; done\n[ $# -gt 0 ] || exit 64\nshift; cd "$WEB" && exec "$@"\n`,
    );
    chmodSync(join(work, "bin/docker"), 0o755);
    const answers = async () => (await fetch(`http://127.0.0.1:${port}/api/v1/state`).catch(() => null))?.ok;
    for (let tries = 0; tries < 200 && !(await answers()); tries++) await new Promise((r) => setTimeout(r, 100));
    const ran = spawnSync(process.execPath, ["tests/scenarios.mjs", String(port), "x", "theme of Petal"], {
      cwd: work,
      encoding: "utf8",
      env: { ...process.env, NAME: "mtest", WEB: web, PATH: `${join(work, "bin")}${delimiter}${process.env.PATH}` },
    });
    const said = ran.stdout + ran.stderr;
    expect(said).toMatch(/^ok +every theme of Petal is saved/m);
    expect(said).not.toContain("FAIL");
    expect(ran.status, said).toBe(0);
  } finally {
    mock.kill();
    rmSync(work, { recursive: true, force: true });
  }
});

// 300 s: in a release the folders are shared from Windows and read slowly beside the Rust stages.
test("The drift stage fails when it finds no finder in web's packages.", { timeout: 300_000 }, () => {
  const drift = (cwd: string) => spawnSync("sh", [join(web, "scripts/drift.sh")], { cwd, encoding: "utf8" });
  const work = mkdtempSync(join(tmpdir(), "drift-"));
  try {
    // As web/ is on the computer in a release: no packages.
    const empty = join(work, "web");
    mkdirSync(join(empty, "node_modules"), { recursive: true });
    for (const folder of ["template", "crates", "images"]) mkdirSync(join(work, folder));
    const none = drift(empty);
    expect(none.stdout).toContain("no finder");
    expect(none.status).toBe(1);
    // A finder with nothing to say passes, and not when a folder it should look at is missing.
    mkdirSync(join(empty, "node_modules/some/design"), { recursive: true });
    writeFileSync(join(empty, "node_modules/some/design/drift.mjs"), "");
    expect(drift(empty).status).toBe(0);
    rmSync(join(work, "crates"), { recursive: true });
    const missing = drift(empty);
    expect(missing.stdout).toContain("../crates is missing");
    expect(missing.status).toBe(1);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
  const real = drift(web);
  expect(real.status, real.stdout + real.stderr).toBe(0);
  // And mandalia's check runs it, where the packages are. Only where the whole product is at hand: a container has no `check`.
  if (existsSync(join(root, "check"))) {
    const check = readFileSync(join(root, "check"), "utf8");
    expect(check).toContain(`drift() { if [ -n "$sealed" ]; then (cd web && sh scripts/drift.sh); else web ${IMAGE} sh scripts/drift.sh; fi; }`);
    expect(check).toContain(`-v "$root/crates:/crates:ro"`);
  }
});

test("Nothing a release runs on the computer itself reads web/node_modules.", async () => {
  const files = (folder: string): string[] =>
    readdirSync(join(root, folder), { withFileTypes: true }).flatMap((entry) =>
      entry.isDirectory() ? files(`${folder}/${entry.name}`) : [`${folder}/${entry.name}`],
    );
  const found: string[] = [];
  let looked = 0;
  const look = (file: string) => {
    const text = readFileSync(join(root, file), "utf8");
    looked += 1;
    for (const [at, whole] of text.split("\n").entries()) {
      let line = whole;
      // Where a container has a volume: the path inside a docker command.
      if (/\bdocker (run|exec) /.test(line)) line = line.replaceAll(/ -v [\w-]+:\/[\w/]*node_modules(:ro)?(?= )/g, "");
      // A program written out for a container: a text that a docker command of the same file is given, or
      // the one way to web's packages.
      const program = /^\s*const (\w+) = "/.exec(line)?.[1];
      if (program && new RegExp(`\\bdocker (run|exec) .*"\\$\\{${program}\\}"|\\bamongPackages\\(\\w+, ${program}\\)`).test(text)) continue;
      // The keys of a lock file, which is read as JSON.
      if (file === "release/github.mjs") line = line.replaceAll(/packages\?\.\[`node_modules\/\$\{\w+\}`\]/g, "");
      if (line.includes("node_modules")) found.push(`${file}:${at + 1}: ${whole.trim().slice(0, 160)}`);
    }
  };
  // Only the folders that are there: the release's web container has no `check`.
  for (const folder of ["tests", "release"]) for (const file of files(folder)) look(file);
  if (existsSync(join(root, "check"))) look("check");
  expect(found).toEqual([]);
  // A test that finds nothing to read proves nothing.
  expect(looked).toBeGreaterThan(10);
  // There is one way to web's packages, in the release's own code: a container with the volume. The scenario
  // takes it and has no line of its own for them.
  const common = readFileSync(join(root, "release/common.mjs"), "utf8");
  expect(common).toContain(`-v mandalia-web-modules:/web/node_modules:ro -w /web ${IMAGE} node --input-type=module -e "\${program}"`);
  const scenarios = readFileSync(join(root, "tests/scenarios.mjs"), "utf8");
  expect(scenarios).toContain("sh(amongPackages(name, read))");
  expect(scenarios).not.toContain("mandalia-web-modules");
  // The line it gives is one cmd.exe can run: " only around the program, and a program with " is refused.
  const { amongPackages } = await import(pathToFileURL(join(root, "release/common.mjs")).href);
  expect(amongPackages("m", "console.log('a')").match(/"/g)).toHaveLength(2);
  expect(() => amongPackages("m", 'console.log("a")')).toThrow();
});
