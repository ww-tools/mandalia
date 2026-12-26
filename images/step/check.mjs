// Runs a product's checks inside a step container. Lines starting with :: are shown to the person.
// Exit codes: 0 passed, 1 the product fails, 3 the computer or the registry is at fault.
import { spawn } from "node:child_process";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";

const phase = process.argv[2];
const plan = JSON.parse(readFileSync("/in/checks.json", "utf8"));
const env = { ...process.env, PATH: `/workspace/node_modules/.bin:${process.env.PATH}` };

function run(command) {
  return new Promise((done) => {
    const p = spawn("sh", ["-c", command], { cwd: "/workspace", env });
    let out = "";
    const hear = (b) => {
      out = (out + b).slice(-60000);
      process.stdout.write(b);
    };
    p.stdout.on("data", hear);
    p.stderr.on("data", hear);
    p.on("close", (code) => done({ ok: code === 0, out }));
  });
}

function fail(what, out, code = 1) {
  writeFileSync("/out/failure.txt", `${what}\n${out.slice(-8000)}`);
  process.exit(code);
}

// A check that fails once and then passes is flaky; that is noted and not held against the work.
async function twice(name, command) {
  const first = await run(command);
  if (first.ok) return first;
  console.log(`::Trying ${name} once more`);
  const second = await run(command);
  if (!second.ok) fail(`${name} failed (${command}):`, second.out);
  console.log(`flaky: ${name}`);
  return second;
}

const literal = (name) => JSON.stringify(name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).replaceAll("$", "\\$").replaceAll("`", "\\`");
const given = (name) => `${plan.test} '${name.replaceAll("'", "'\\''")}'`;

// Runs one named test, once: the product's own way, or Vitest and then Playwright.
async function named(name) {
  if (plan.test) return run(given(name));
  rmSync("/tmp/t.json", { force: true });
  const r = await run(`vitest run --reporter=json --outputFile=/tmp/t.json -t ${literal(name)}`);
  let report = {};
  try {
    report = JSON.parse(readFileSync("/tmp/t.json", "utf8"));
  } catch {}
  // On the old code, other new test files may not load. That does not undo a pass of this one.
  if (report.numPassedTests > 0 && (r.ok || (phase === "before" && report.numFailedTests === 0))) return { ok: true, out: r.out };
  const e = await run(`playwright test -g ${literal(name)}`);
  return { ok: e.ok, out: `${r.out.slice(-3000)}\n${e.out.slice(-3000)}` };
}

// The product without the change: which of the named tests pass there all the same.
if (phase === "before") {
  console.log("::Checking that the new tests prove something");
  const passed = [];
  // Pages that cannot be built from the old code cannot show what is new.
  if ((await run(plan.build)).ok) {
    for (const name of plan.tests) if ((await named(name)).ok) passed.push(name);
  }
  writeFileSync("/out/before.json", JSON.stringify(passed));
  process.exit(0);
}

if (phase === "install") {
  console.log("::Fetching packages");
  const r = await run(plan.install);
  if (!r.ok) {
    const network = /ECONN|ETIMEDOUT|EAI_AGAIN|ENOSPC|socket hang up|network|50[0-9] /i.test(r.out);
    fail("The packages could not be installed:", r.out, network ? 3 : 1);
  }
  process.exit(0);
}

for (const c of plan.checks) {
  console.log(`::Checking: ${c.name}`);
  await twice(c.name, c.run);
}
for (const name of plan.tests) {
  console.log("::Checking what was asked for");
  if (plan.test) {
    await twice(`the test "${name}"`, given(name));
    continue;
  }
  const r = await named(name);
  if (!r.ok) fail(`The test "${name}" does not exist or does not pass:`, r.out);
}
for (const command of plan.commands) {
  console.log("::Checking what was asked for");
  await twice("what was asked for", command);
}

console.log("::Starting it once");
mkdirSync("/tmp/data", { recursive: true });
const { command, path, port } = plan.health;
const app = spawn("sh", ["-c", `exec ${command}`], { cwd: "/workspace", env: { ...env, PORT: String(port), DATA_DIR: "/tmp/data" } });
let said = "";
app.stdout.on("data", (b) => (said += b));
app.stderr.on("data", (b) => (said += b));
let gone = false;
app.on("exit", () => (gone = true));
for (let i = 0; i < 60 && !gone; i++) {
  await new Promise((r) => setTimeout(r, 500));
  const ok = await fetch(`http://127.0.0.1:${port}${path}`).then((r) => r.ok, () => false);
  if (ok) process.exit(0);
}
fail(`It does not start and answer at ${path} (${command}):`, said);
