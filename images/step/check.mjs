// Runs a product's checks inside a step container. Lines starting with :: are shown to the person.
// Exit codes: 0 passed, 1 the product fails, 3 the computer, the network or the registry is at fault.
import { spawn, spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";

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

// Each check that failed, by name: "check:<name>", "install", "start", or "asked" for what the ticket
// asked for. With `plan.all` the run goes on after a failure, to find every one.
const failed = [];

function stop(code) {
  writeFileSync("/out/failures.json", JSON.stringify(failed));
  process.exit(code);
}

function fail(name, what, out, code = 1) {
  failed.push({ name, output: out.slice(-4000) });
  writeFileSync("/out/failure.txt", `${what}\n${out.slice(-8000)}`);
  if (!plan.all || name === "install") stop(code);
}

// A check that fails once and then passes is flaky; that is noted and not held against the work.
// The engine gives the second run time of its own when it reads the "Trying" line (`again`, steps.rs).
async function twice(id, name, command) {
  const first = await run(command);
  if (first.ok) return first;
  console.log(`::Trying ${name} once more`);
  const second = await run(command);
  if (!second.ok) fail(id, `${name} failed (${command}):`, second.out);
  else console.log(`flaky: ${name}`);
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

// What the relay could not reach ("unreached") or would not ("refused") for this step since it was last
// asked, as pairs of host and state. None from no relay, or from one that cannot say yet.
async function trouble() {
  try {
    const r = await fetch(new URL("/trouble", process.env.HTTPS_PROXY), { signal: AbortSignal.timeout(5000) });
    return r.ok ? Object.entries(await r.json()) : [];
  } catch {
    return [];
  }
}

if (phase === "install") {
  console.log("::Fetching packages");
  // Emptied, so that what is read afterwards is this install's own.
  await trouble();
  const r = await run(plan.install);
  if (!r.ok) {
    const asked = await trouble();
    const hosts = (state) => asked.filter(([, s]) => s === state).map(([host]) => host).join(", ");
    // The relay knows which host it could not reach: then it is an outage, whatever the tool printed.
    const [unreached, barred] = [hosts("unreached"), hosts("refused")];
    // Words decide only what the relay cannot see: a registry's own error, a full disk, a transfer
    // cut midway. npm's, then those of pip, cargo, Go and Maven. A package or version that does not
    // exist must not match, so a package's name or a download's size is never enough; Go's bare EOF
    // counts only after its official address.
    const network =
      /\bECONN|ETIMEDOUT|EAI_AGAIN|ENOSPC|socket hang up|(?<![\w-])network(?![\w-])|(?<![\d.])50[0-9] (?![kMG]?i?B\b)|NewConnectionError|ReadTimeoutError|ProxyError|Max retries exceeded|name resolution|No space left|spurious|Could ?n.t (connect to|resolve (host|proxy))|download of config\.json failed|dial tcp|i\/o timeout|TLS handshake timeout|proxyconnect|Could not transfer|Connect(ion)? (timed out|refused|reset)|UnknownHost|Get "https:\/\/proxy\.golang\.org\/[^"\s]*": (unexpected EOF|EOF|Bad Gateway)/i.test(
        r.out,
      );
    // What the relay or Maven refuses stays refused: the product asks somewhere other than the
    // official registry, whatever else the words say.
    const refused = /403 Forbidden|Forbidden \(403\)|status code:? 403|response 403|HTTP code 403|: Forbidden\b|maven-default-http-blocker/i.test(r.out);
    let what = "The packages could not be installed:";
    if (unreached) what = `The packages could not be installed: ${unreached} could not be reached from this computer. That is the network's fault, not the work's.`;
    else if (barred) what = `The packages could not be installed: a step may not reach ${barred}. Packages come only from the official registries of the languages that mandalia.json names.`;
    fail("install", what, r.out, unreached || (network && !refused && !barred) ? 3 : 1);
  }
  process.exit(0);
}

// What a library has, the product does not keep of its own. The library's finder says what that is,
// from the copy in the product, whatever the product's mandalia.json lists as checks. It runs first,
// before a check could touch the copy.
const through = fileURLToPath(new URL("./finder.mjs", import.meta.url));
// A copy lies in vendor/, a package where the package.json that names it installed it.
const libraries = (plan.libraries ?? []).map((name) => [name, `vendor/${name}`]);
for (const folder of ["", ...readdirSync("/workspace", { withFileTypes: true }).filter((e) => e.isDirectory()).map((e) => `${e.name}/`)]) {
  if (folder === "node_modules/" || !existsSync(`/workspace/${folder}package.json`)) continue;
  const all = JSON.parse(readFileSync(`/workspace/${folder}package.json`, "utf8"));
  for (const [name, at] of Object.entries({ ...all.dependencies, ...all.devDependencies })) {
    // As mandalia publishes a library: the packed file of a release.
    if (/^https:\/\/github\.com\/[^/]+\/[^/]+\/releases\/download\/v/.test(at)) libraries.push([name, `${folder}node_modules/${name}`]);
  }
}
for (const [library, place] of libraries) {
  const finder = `${place}/design/drift.mjs`;
  if (!existsSync(`/workspace/${finder}`)) continue;
  console.log("::Looking for parts of its own that a library has");
  const r = await run(`'${process.execPath}' '${through}' ${finder}`);
  if (!r.ok) fail(`drift:${library}`, `The product keeps its own of what ${library} has. Use the one in ${place} and remove these (${finder}):`, r.out);
}

// The product that is itself a library: its finder must answer the way mandalia reads it, or other
// products get wrong results without an error. It is tried over a folder that holds only a copy.
if (plan.shares && existsSync(`/workspace/${plan.shares}/design/drift.mjs`)) {
  console.log("::Checking how the finder it shares answers");
  const root = mkdtempSync(join(tmpdir(), "finder-"));
  // A copy, never a link: Node resolves links, and the finder would then look elsewhere.
  cpSync(`/workspace/${plan.shares}`, `${root}/vendor/${plan.slug}`, { recursive: true, dereference: true, filter: (from) => basename(from) !== "node_modules" });
  for (const [folder, up] of [["", ""], ["empty", "../"]]) {
    mkdirSync(join(root, folder), { recursive: true });
    const finder = `${up}vendor/${plan.slug}/design/drift.mjs`;
    const r = spawnSync(process.execPath, [through, finder], { cwd: join(root, folder), encoding: "utf8" });
    const odd = r.stdout.split("\n").some((line) => line.trim() && !/^exception: .+?:\d+: \S/.test(line.trim()));
    if (r.status === 0 && !odd) continue;
    rmSync(root, { recursive: true, force: true });
    const must = `Run with no arguments over a folder with nothing of its own, from that folder and from one below it (through ../vendor), ${plan.shares}/design/drift.mjs must exit 0 and print nothing but lines "exception: file:line: reason": no heading, no total. It prints one line for each finding and exits 0 only when nothing is left.`;
    fail(`drift:${plan.slug}`, must, `node ${finder} ended with ${r.status} and printed:\n${r.stdout}${r.stderr}`);
  }
  rmSync(root, { recursive: true, force: true });
}

for (const c of plan.checks) {
  console.log(`::Checking: ${c.name}`);
  await twice(`check:${c.name}`, c.name, c.run);
}
// A tab is never left empty. The script is the template's, which no product can change here.
if (plan.pages) {
  console.log("::Checking the picture in the browser tab");
  const script = fileURLToPath(new URL(existsSync("/opt/mandalia/template") ? "./template/tools/icon.mjs" : "../../template/tools/icon.mjs", import.meta.url));
  const r = await run(`'${process.execPath}' '${script}' '${plan.pages.replaceAll("'", "'\\''")}'`);
  if (!r.ok) fail("icon", "The product has no picture of its own for the browser tab:", r.out);
}
for (const name of plan.tests) {
  console.log("::Checking what was asked for");
  if (plan.test) {
    await twice("asked", `the test "${name}"`, given(name));
    continue;
  }
  const r = await named(name);
  if (!r.ok) fail("asked", `The test "${name}" does not exist or does not pass:`, r.out);
}
for (const command of plan.commands) {
  console.log("::Checking what was asked for");
  await twice("asked", "what was asked for", command);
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
  if (ok) stop(failed.length ? 1 : 0);
}
fail("start", `It does not start and answer at ${path} (${command}):`, said);
stop(1);
