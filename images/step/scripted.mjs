// Stands in for Claude in tests. What it does is chosen by words in the brief:
// FAIL-CHECK-ONCE, FAIL-REVIEW-ONCE, SLOW, CLASH, ASK, BAD-ANSWER-ONCE, HANG, LIMIT, SIGNED-OUT, NEVER, NOTICES, DIGS, TWICE,
// PROVES-NOTHING, SAME-MISTAKE, NO-PICTURE-ONCE, FETCH-SOURCE, NEEDS-SOURCE, WITH-KEY, MAKES-LIBRARY, USES-LIBRARY,
// CHANGES-LIBRARY-ONCE, NEW-PARTS, STOPS-WITH-NEW-PARTS, FOR-LIBRARY, BRINGS-FINDER, KEEPS-OWN, HELPERS, LEAVES-SERVER,
// SPEEDUP (in a ticket's title: a performance hunt of that product finds two speed-ups, one without a number), NEEDS-TOOLS.
// Sorting, tickets and filling answer the fields that take judgement.
import { execSync } from "node:child_process";
import { appendFileSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { connect, createServer } from "node:net";
import { says } from "./scripted-words.mjs";

/** What the relay answers, and what the stand-in source says through it. */
const reach = (host) =>
  new Promise((done) => {
    const proxy = new URL(process.env.HTTPS_PROXY);
    let got = "";
    const s = connect(Number(proxy.port), proxy.hostname, () => s.write(`CONNECT ${host}:443 HTTP/1.1\r\n\r\n`));
    s.setTimeout(10_000, () => s.destroy());
    s.on("data", (d) => (got += d));
    s.on("error", () => {});
    s.on("close", () => done(`${got.split(" ")[1] ?? "nothing"} ${got.split("\r\n\r\n")[1] ?? ""}`.trim()));
  });

const kind = process.argv[2];
const brief = readFileSync("/in/brief.md", "utf8");
const has = (w) => says(brief, w);
const say = (o) => console.log(JSON.stringify(o));
const give = (o) => writeFileSync("/out/result.json", JSON.stringify(o));
const result = (more = {}) => say({ type: "result", subtype: "success", is_error: false, usage: { input_tokens: 10, output_tokens: 5 }, total_cost_usd: 0.01, ...more });
const end = (more) => {
  result(more);
  process.exit(0);
};
say({ type: "assistant", message: { content: [{ type: "tool_use", name: "Read", input: { file_path: "/in/brief.md" } }] } });

if (has("HELPERS") && kind === "build") {
  for (const task_id of ["one", "two"]) {
    say({ type: "system", subtype: "task_started", task_id, task_type: "local_agent" });
    say({ type: "system", subtype: "task_notification", task_id, status: "completed" });
  }
}
if (has("HANG")) await new Promise((r) => setTimeout(r, 3_600_000));
if (has("LIMIT") && !has("Their answer")) {
  say({ type: "rate_limit_event", rate_limit_info: { status: "rejected", rateLimitType: "five_hour", utilization: 1, resetsAt: Math.floor(Date.now() / 1000) + 15 } });
  end({ is_error: true, result: "limit" });
}

const ask = { text: "Which color should it be?", options: [{ label: "Pink", effect: "Warm" }, { label: "Blue", effect: "Cool" }], recommended: 0 };
const criteria = [{ kind: "screen", text: "It shows the new words" }];

// The lowest open release the brief lists, or a number after every finished one.
const release = () => Number(/Releases still open: (\d+) =/.exec(brief)?.[1]) || "99.0.0";
const judged = () => ({ size: 2, milestone: "First", release: release(), area: "Words" });

if (kind === "fill") {
  const tickets = JSON.parse(readFileSync("/in/tickets.json", "utf8"));
  const areas = existsSync("/in/areas.json") ? JSON.parse(readFileSync("/in/areas.json", "utf8")) : [];
  give({
    areas: areas.map(({ id, name }) => ({ id, line: `What belongs to ${name}.` })),
    items: tickets.map(({ ticket, title, lacks }) => ({
      ticket,
      ...judged(),
      ...(lacks.includes("description") ? { body: title } : {}),
      ...(lacks.includes("finished_when") ? { criteria } : {}),
    })),
  });
  end();
}
if (kind === "plan") {
  if (!existsSync("/in/answers.md")) {
    give({ outcome: "questions", questions: [ask, { ...ask, text: "Who is it for?" }] });
    end();
  }
  mkdirSync("/out/screens", { recursive: true });
  writeFileSync("/out/screens/home.html", "<h1>Home</h1>");
  const wish = readFileSync("/in/request.md", "utf8");
  give({
    outcome: "plan",
    plan: { name: "Test product", key: "TST", kind: wish.includes("WEBSITE") ? "website" : wish.includes("ARTIFACT") ? "artifact" : "app", purpose: wish.slice(0, 200), audience: "Testers", features: ["One"], left_out: [], screens: [{ id: "home", name: "Home", shows: "Words" }], saves: "Nothing", internet: false, sources: says(wish, "WITH-KEY") ? [{ host: "service.stand-in.dev", purpose: "The words to show.", key: { name: "STAND_IN_KEY", from: "Made up for tests." } }] : [], milestones: [{ name: "First", try_it: "Open it" }], assumptions: [] },
  });
  end();
}
if (kind === "tickets") {
  const t = (title, depends_on = []) => ({ title, type: "story", epic: "All", body: readFileSync("/in/request.md", "utf8"), priority: "high", estimate: 1, milestone: 0, release: release(), area: "Words", depends_on, criteria });
  give({ tickets: [t("Show the first words"), t("Show more words", [0])] });
  end();
}
if (kind === "build") {
  const key = brief.match(/^# (\S+):/)[1];
  if (has("NEEDS-SOURCE") && !has("Decided by the person")) {
    const adds = { option: 0, host: "source.stand-in.dev", purpose: "The words to show." };
    give({ outcome: "blocked", summary: "s", plain_summary: "A site is needed.", question: { ...ask, adds }, discovered: [] });
    end();
  }
  if (has("ASK") && !has("Decided by the person")) {
    give({ outcome: "blocked", summary: "s", plain_summary: "A choice is needed.", question: ask, discovered: [] });
    end();
  }
  if (has("BAD-ANSWER-ONCE") && !has("Your last answer was refused")) {
    give({ outcome: "done", nonsense: true });
    end();
  }
  if (has("SLOW")) await new Promise((r) => setTimeout(r, 6000));
  const git = (c) => execSync(`git -c user.name=t -c user.email=t@t ${c}`, { cwd: "/workspace", encoding: "utf8" });
  if (has("another ticket changed the same places first")) {
    const shared = "/workspace/src/shared.ts";
    const both = readFileSync(shared, "utf8") + git("show origin/main:src/shared.ts");
    try {
      git("merge origin/main");
    } catch {}
    writeFileSync(shared, both);
    git("add -A");
    git("commit -qm joined");
    give({ outcome: "done", summary: "s", plain_summary: "Joined.", question: null, discovered: [] });
    end();
  }
  // The repair of a break made by hand mends the file that was broken.
  // No page imports the files written under src/, which Petal's finder would report: each says why it stays.
  const KEPT = "// petal: written by the stand-in\n";
  if (/^# \S+: Fix the .+ check after manual changes/.test(brief)) writeFileSync("/workspace/src/broken.ts", `${KEPT}export const mended: number = 1;\n`);
  if (has("CLASH")) writeFileSync("/workspace/src/shared.ts", `${KEPT}export const from_${key.replace("-", "_")} = 1;\n`);
  // The ticket names the library it means: /in/libraries holds what every product here shares.
  const meant = () => /\bLIBRARY=([a-z0-9-]+)/.exec(brief)[1];
  const forLibrary = () => [{ title: "Noticed for the parts", body: "Plain", product: meant() }];
  const discovered = has("FOR-LIBRARY") ? forLibrary() : has("NOTICES") ? ["plain", "again", "choice", "choice two", "untrue"].map((x) => ({ title: `Noticed ${x}`, body: "Plain" })) : has("DIGS") ? [{ title: `Deeper ${key}`, body: "DIGS" }] : has("TWICE") ? [{ title: "Noticed the slow word list", body: "Plain" }] : [];
  // A new product already names the library it starts with: another one is added beside it.
  const uses = (library) => {
    const file = "/workspace/mandalia.json";
    const text = readFileSync(file, "utf8");
    if (!text.includes('"libraries": [')) return manifest(`"libraries": ["${library}"]`);
    writeFileSync(file, text.replace(/"libraries": \[([^\]]*)\]/, (_, had) => `"libraries": [${had}, "${library}"]`));
  };
  const tried = has("The last try did not pass");
  const bad = (has("FAIL-CHECK-ONCE") && !tried) || has("NEVER");
  mkdirSync("/workspace/src/words", { recursive: true });
  writeFileSync(`/workspace/src/words/${key}.ts`, bad ? `${KEPT}export const bad: number = "${Date.now()}";\n` : `${KEPT}export const word = "${key} ${Date.now()}";\n`);
  if (has("PROVES-NOTHING")) {
    // The first test would pass without the change; after it is handed back, the next one would not.
    const [load, look] = tried ? [`import { word } from "./${key}";\n`, `expect(word).toContain("${key}")`] : ["", "expect(1).toBe(1)"];
    writeFileSync(`/workspace/src/words/${key}.test.ts`, `import { expect, test } from "vitest";\n${load}\ntest("the new words are there", () => ${look});\n`);
  }
  // An artifact is opened in a browser before it is published, and an empty page is refused.
  if (has("ARTIFACT")) writeFileSync("/workspace/src/App.tsx", "export function App() {\n  return <main>Words to see</main>;\n}\n");
  const manifest = (line) => writeFileSync("/workspace/mandalia.json", readFileSync("/workspace/mandalia.json", "utf8").replace('"schema": 1,', `"schema": 1,\n  ${line},`));
  // A tool of the product's own, asked for by a name Debian does not have until the builder is told so.
  if (has("NEEDS-TOOLS")) {
    const file = "/workspace/mandalia.json";
    const text = readFileSync(file, "utf8");
    if (has("A tool this product names does not exist")) writeFileSync(file, text.replace("no-such-package", "jq"));
    else if (!text.includes('"tools"')) manifest('"tools": { "packages": ["no-such-package"] }');
  }
  if (has("MAKES-LIBRARY")) {
    mkdirSync("/workspace/petal", { recursive: true });
    writeFileSync("/workspace/petal/word.ts", 'export const shared = "petal";\n');
    manifest('"shares": "petal"');
  }
  // A finder that knows one part, and a product that keeps its own of it until asked to stop.
  if (has("BRINGS-FINDER")) {
    mkdirSync("/workspace/petal/design", { recursive: true });
    const finder = 'import { existsSync } from "node:fs";\n\nif (existsSync("src/own-part.ts")) {\n  console.log("src/own-part.ts: the library has this part");\n  process.exitCode = 1;\n}\n';
    writeFileSync("/workspace/petal/design/drift.mjs", finder);
  }
  if (has("KEEPS-OWN")) writeFileSync("/workspace/src/own-part.ts", `${KEPT}export const own = 1;\n`);
  if (has("instead of own parts")) {
    // Not Petal, which the product starts with and has a finder of its own.
    const [library] = readdirSync("/in/libraries").filter((l) => l !== "petal" && existsSync(`/in/libraries/${l}/design/drift.mjs`));
    cpSync(`/in/libraries/${library}`, `/workspace/vendor/${library}`, { recursive: true });
    uses(library);
    rmSync("/workspace/src/own-part.ts");
  }
  if (has("NEW-PARTS")) writeFileSync("/workspace/petal/word.ts", 'export const shared = "newer petal";\n');
  if (has("USES-LIBRARY")) {
    const library = meant();
    cpSync(`/in/libraries/${library}`, `/workspace/vendor/${library}`, { recursive: true });
    uses(library);
    // Passes every check, and does not start with the newer parts while its data says "stop".
    if (has("STOPS-WITH-NEW-PARTS")) {
      const stop = `import { existsSync as there, readFileSync as read } from "node:fs";\nconst word = new URL("./vendor/${library}/word.ts", import.meta.url);\nif (there(\`\${process.env.DATA_DIR}/stop\`) && read(word, "utf8").includes("newer")) process.exit(1);\n`;
      writeFileSync("/workspace/server.js", stop + readFileSync("/workspace/server.js", "utf8"));
    }
  }
  if (has("CHANGES-LIBRARY-ONCE")) {
    const library = meant();
    if (tried) cpSync(`/in/libraries/${library}/word.ts`, `/workspace/vendor/${library}/word.ts`);
    else appendFileSync(`/workspace/vendor/${library}/word.ts`, "export const mine = 1;\n");
  }
  execSync("git add -A && git -c user.name=t -c user.email=t@t commit -qm work", { cwd: "/workspace" });
  const summary = has("FETCH-SOURCE") ? `source ${await reach("source.stand-in.dev")}; other ${await reach("other.stand-in.dev")}` : "s";
  const times = { condition: "Listing the words", before: 900, after: 90, unit: "ms", variation: 20 };
  const measured = brief.includes("This ticket is from a performance hunt") ? { conditions: [times], risk: "low", why_risk: "One query changes." } : undefined;
  give({ outcome: "done", summary, plain_summary: `New words from ${key}.`, question: null, discovered, measured });
  // As Claude Code does with a server the worker left in the background: the result is out, and the
  // program does not end.
  if (has("LEAVES-SERVER")) {
    createServer().listen(0);
    result();
    await new Promise(() => {});
  }
  end();
}
if (kind === "hunt") {
  const found = (title, today) => ({
    title, place: "database", measured: "Time to list the words", method: "node /opt/mandalia/measure.mjs run -- node list.js", today, unit: "ms", expected: 60,
    bad_conditions: "4 s on a slow processor", why_risk: "One query changes.", lower_risk: "A test of the list.", win: "high", risk: "low", body: "Read the words once.", criteria, ...judged(),
  });
  const wanted = says(readFileSync("/in/tickets.md", "utf8"), "SPEEDUP");
  give({ findings: wanted ? [found("Replace the slow word list query", 900), found("Cache the words", null)] : [] });
  end();
}
if (kind === "sort") {
  // Long enough for a test to see that sorting is under way.
  await new Promise((r) => setTimeout(r, 2000));
  const waiting = JSON.parse(readFileSync("/in/waiting.json", "utf8"));
  const first = waiting.find((x) => !/again|choice|untrue/.test(x.title));
  give({
    items: waiting.map(({ ticket, title, body }) => {
      const it = { ticket, why: "Looked at it.", ...judged() };
      if (title.includes("untrue")) return { ...it, verdict: "drop" };
      if (title.includes("again")) return { ...it, verdict: "same", into: first.ticket };
      const work = { body, priority: "medium", criteria };
      return title.includes("choice") ? { ...it, ...work, verdict: "ask", question: { ...ask, drops: 1 } } : { ...it, ...work, verdict: "build" };
    }),
  });
  end();
}
if (kind === "review") {
  // One small real picture for each criterion that is to be seen on screen.
  const listed = brief.split("\n## It is done when\n")[1]?.split("\nThe change is /in/change.diff")[0] ?? "";
  const forgets = has("NO-PICTURE-ONCE") && !has("Your last answer was refused");
  const seen = forgets ? [] : [...listed.matchAll(/^(\d+)\. \[screen\]/gm)].map(([, n]) => ({ criterion: Number(n), picture: `criterion-${n}.png` }));
  mkdirSync("/out/screens", { recursive: true });
  const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==", "base64");
  for (const s of seen) writeFileSync(`/out/screens/${s.picture}`, png);
  if (has("SAME-MISTAKE") && !has("Problems found last time")) {
    const claim = "The words lack a full stop";
    const list = existsSync("/in/found-before.md") ? readFileSync("/in/found-before.md", "utf8") : "";
    const before = list.split("\n").find((l) => l.endsWith(`: ${claim}`));
    give({ findings: [{ blocking: true, claim, proof: "Looked", same_as: before ? before.slice(2, before.indexOf(":")) : null }], seen });
    end();
  }
  give({ findings: has("FAIL-REVIEW-ONCE") && !has("Problems found last time") ? [{ blocking: true, claim: "The words are wrong", proof: "Looked" }, { blocking: true, claim: "No proof", proof: "" }] : [], seen });
  end();
}
if (kind === "diagnose") {
  give(has("NEVER") ? { outcome: "rewrite", why: "It was unclear.", body: "NEVER, but clearer", criteria } : { outcome: "rewrite", why: "It was unclear.", body: "Clearer now", criteria });
  end();
}
