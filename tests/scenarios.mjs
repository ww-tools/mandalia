// Whole-system scenarios against a running scripted instance: node tests/scenarios.mjs PORT TOKEN [names...]
const [port, token, ...only] = process.argv.slice(2);
const base = `http://127.0.0.1:${port}/api/v1`;
const { command } = await import("./command.mjs");
const { amongPackages } = await import("../release/common.mjs");
const { readFileSync } = await import("node:fs");
const http = await import("node:http");
const name = process.env.NAME;
// A manifest as Biome lays it out: as JSON.stringify writes it, but a list of plain values on one line where it fits.
const laidOut = (m) =>
  `${JSON.stringify(m, null, 2).replace(/^( *)(.*)\[\n((?:\1  (?:".*"|[\w.+-]+),?\n)+)\1\](,?)$/gm, (all, pad, before, items, comma) => {
    const line = `${pad}${before}[${items.trim().split(/\n */).join(" ")}]${comma}`;
    return line.length > 120 ? all : line;
  })}\n`;
const sh = (c, env, timeout) => command(c, { env, timeout }).trim();

async function call(method, path, body) {
  const r = await fetch(base + path, { method, headers: { authorization: `Bearer ${token}`, "content-type": "application/json" }, body: body && JSON.stringify(body) });
  const text = await r.text();
  const v = text.startsWith("{") || text.startsWith("[") ? JSON.parse(text) : text;
  if (!r.ok) throw Object.assign(new Error(`${method} ${path}: ${r.status} ${v.message ?? text}`), { code: v.code, status: r.status });
  return v;
}
const get = (p) => call("GET", p);
const post = (p, b) => call("POST", p, b ?? {});
// Waits until `look` finds something. Without a limit it gives up only when no ticket has moved for
// QUIET seconds: how long many steps take together depends on the computer.
const QUIET = 300;
const AT_MOST = 1800;
const moves = async () => JSON.stringify((await get("/tickets")).map((t) => [t.key, t.status, t.working_on, t.working_since]));
async function until(what, look, seconds) {
  const begun = Date.now();
  let [last, seen, since, asked] = [null, null, begun, 0];
  while (Date.now() < Math.min(since + (seconds ?? QUIET) * 1000, begun + AT_MOST * 1000)) {
    last = await look().catch((e) => e);
    if (last && !(last instanceof Error)) return last;
    if (!seconds && Date.now() - asked > 2000) {
      asked = Date.now();
      // While a scenario restarts the engine nothing answers, and so nothing is known to have moved.
      const now = await moves().catch(() => seen);
      if (now !== seen) [seen, since] = [now, Date.now()];
    }
    await new Promise((r) => setTimeout(r, 400));
  }
  throw new Error(`waited ${Math.round((Date.now() - begun) / 1000)} s for: ${what} (${last instanceof Error ? last.message : "not yet"})`);
}
const same = (a, b, what) => {
  if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error(`${what}: ${JSON.stringify(a)} is not ${JSON.stringify(b)}`);
};

// An answer at one of mandalia's addresses on this computer: a product's, or without one its own.
// fetch does not let the host be chosen.
const visit = (slug, path, headers = {}) => new Promise((yes, no) => {
  const host = `${slug ? `${slug}.` : ""}localhost:${port}`;
  http.get({ host: "127.0.0.1", port, path, headers: { host, ...headers }, timeout: 10000 }, (r) => {
    let text = "";
    r.on("data", (b) => (text += b)).on("end", () => yes({ status: r.statusCode, headers: r.headers, text }));
  }).on("timeout", function () { this.destroy(new Error("no answer")); }).on("error", no);
});
const cookieOf = (answer) => answer.headers["set-cookie"][0].split(";")[0];
const sentTo = (answer) => {
  const to = new URL(answer.headers.location);
  return to.pathname + to.search;
};
let session;
// A product's address answers only a browser the person let in: the cookie that one has for it.
async function passFor(slug) {
  if (!session) {
    const link = new URL((await post("/links")).link);
    session = cookieOf(await visit(null, link.pathname + link.search, { "sec-fetch-site": "none" }));
  }
  const code = await visit(null, `/pass?to=${slug}&at=%2F`, { cookie: session });
  return cookieOf(await visit(slug, sentTo(code)));
}
const asPerson = async (slug, path = "/") => visit(slug, path, { cookie: await passFor(slug) });

// A finished small product, made once and shared by the scenarios that only need tickets.
let shared;
async function product(wish = "Show words on a page") {
  const p = await post("/products", { idea: wish });
  const plan = (await get(`/products/${p.key}`)).plans[0].id;
  const asked = await until("questions", async () => (await get(`/plans/${plan}`)).items.length && (await get(`/plans/${plan}`)));
  for (const i of asked.items) await post(`/plans/${plan}/answers`, { item: i.id, answer: i.ask.options[0].label });
  await until("a plan", async () => (await get(`/plans/${plan}`)).plan.state === "draft");
  const made = await post(`/plans/${plan}/approve`);
  await until("tickets", async () => (await get(`/tickets?product=${made.key}`)).length >= 3);
  return made;
}
const ready = () => (shared ??= product());
const ticket = (key) => get(`/tickets/${key}`);
const settled = (key) => until(`${key} done`, async () => {
  const t = await ticket(key);
  if (t.ticket.status === "done") return t;
  // Where it got stuck, for the report of a failed release.
  throw new Error(`${t.ticket.status}: ${kinds(t).join(" ")} ${t.attempts.at(-1)?.detail ?? ""}`.replace(/\s+/g, " ").slice(0, 300));
});
// At rest: what runs is main, and every finished change is in a finished version, so no version is being
// written or due. A version step has no ticket. It holds for longer than the ten seconds between two looks
// for versions, so what moves main or starts the app anew cannot come just after.
async function atRest(key, also = async () => true) {
  let seen;
  let since;
  await until(`${key} at rest`, async () => {
    const card = (await get("/state")).products.find((x) => x.key === key);
    const { product: p, releases } = await get(`/products/${key}`);
    if (!card.version || card.later !== 0 || p.main_commit !== p.released_commit || !(await also())) {
      seen = undefined;
      return false;
    }
    const now = JSON.stringify([p.main_commit, releases.map((r) => r.released_at)]);
    if (now !== seen) [seen, since] = [now, Date.now()];
    return Date.now() - since > 15_000;
  });
}
// Runs a command where the stand-in for Cloudflare keeps its sign-in, also before anything was published.
const publisher = (c) => {
  sh(`docker volume create --label mandalia.name=${name} ${name}-publisher`);
  sh(`docker run --rm --user 0 --label mandalia.name=${name} -v ${name}-publisher:/pub mandalia/step sh -c "${c}"`);
};
async function add(title, body = "Plain", more = {}) {
  const p = await ready();
  return (await post("/tickets", { product: p.key, title, body, status: "todo", priority: "highest", ...more })).key;
}
// When another ticket of the same product is merged first, mandalia joins that in and checks again, as it should, so such a complete round is left out.
const kinds = (t) =>
  t.attempts
    .map((a) => `${a.kind}:${a.outcome}`)
    .join(" ")
    // Taking in a library begins at the checks and is not reviewed, so neither is its round.
    .replaceAll(t.attempts[0]?.kind === "check" ? /merge:stopped build:ok check:ok (review:ok )?/g : "merge:stopped build:ok check:ok review:ok ", "")
    .split(" ");

const all = {
  async "every theme of Petal is saved"() {
    // The Petal the instance was built with is the one among web's packages. Those are not on the computer in a
    // release, so nothing is imported here: release/common.mjs has the one way to them.
    const read = "import { lookChoices } from './node_modules/petal/ui/look.js'; console.log(JSON.stringify(lookChoices))";
    const choices = JSON.parse(sh(amongPackages(name, read)));
    const fields = { colors: "colors", type: "typefaces", size: "text_size" };
    const settings = async () => (await get("/state")).settings;
    const before = await settings();
    try {
      for (const [kind, field] of Object.entries(fields))
        for (const [key, title] of Object.entries(choices[kind])) {
          await call("PATCH", "/settings", { [field]: key }).catch((e) => {
            throw new Error(`${title}: cannot be saved: ${e.message}`);
          });
          same((await settings())[field], key, `${title}: read back`);
        }
    } finally {
      await call("PATCH", "/settings", Object.fromEntries(Object.values(fields).map((field) => [field, before[field]])));
    }
  },
  async "an idea becomes a product that opens"() {
    const p = await ready();
    const work = await until("both tickets done", async () => {
      const t = await get(`/tickets?product=${p.key}`);
      return t.every((x) => x.status === "done") && t;
    });
    same(work.filter((t) => t.type === "epic").length, 1, "epics");
    const first = await ticket(work.find((t) => t.type !== "epic").key);
    same(kinds(first), ["build:ok", "check:ok", "review:ok", "merge:ok", "release:ok"], "steps");
    const state = (await get("/state")).products.find((x) => x.key === p.key);
    same(state.run_state, "running", "state");
    const page = await asPerson(p.slug).catch(() => null);
    const html = sh(`docker exec ${name}-engine bash -c "exec 3<>/dev/tcp/${name}-app-${p.slug}/3000; printf 'GET / HTTP/1.0\\r\\n\\r\\n' >&3; cat <&3"`);
    if (!html.includes("<title>Test product</title>")) throw new Error(`the product does not show its page (${page?.status})`);
    const files = sh(`docker exec ${name}-engine git -C /products/${p.slug} log --oneline`);
    if (files.split("\n").length < 5) throw new Error("the person's folder is behind");
  },
  async "a step's helpers are counted"() {
    await ready();
    const key = await add("Built with helpers", "HELPERS");
    const t = await settled(key);
    same(t.attempts.find((a) => a.kind === "build").helpers, 2, "helpers of the build");
  },
  async "a server left running does not keep a finished step open"() {
    const t = await settled(await add("Leaves a server", "LEAVES-SERVER"));
    same(kinds(t), ["build:ok", "check:ok", "review:ok", "merge:ok", "release:ok"], "steps");
  },
  async "a failed check is given back and fixed"() {
    const t = await settled(await add("Fails once", "FAIL-CHECK-ONCE"));
    same(kinds(t), ["build:ok", "check:work", "build:ok", "check:ok", "review:ok", "merge:ok", "release:ok"], "steps");
  },
  async "a test that proves nothing is handed back once"() {
    const criteria = [{ kind: "test", text: "The words are there", run: "the new words are there" }];
    const t = await settled(await add("Weak test", "PROVES-NOTHING", { criteria }));
    same(kinds(t), ["build:ok", "check:work", "build:ok", "check:ok", "review:ok", "merge:ok", "release:ok"], "steps");
    const why = t.attempts[1].detail;
    if (!/passes without your change/.test(why) || !why.includes("the new words are there")) throw new Error(why);
  },
  async "a failed review is given back, and a claim without proof does not block"() {
    const t = await settled(await add("Review fails once", "FAIL-REVIEW-ONCE"));
    same(t.attempts.filter((a) => a.kind === "review").map((a) => a.outcome), ["work", "ok"], "reviews");
    same(t.attempts.find((a) => a.kind === "review").findings.map((f) => f.blocking), [true, false], "findings");
  },
  async "a review that passes keeps pictures of what it saw"() {
    const criteria = [{ kind: "screen", text: "It shows the new words" }];
    const t = await settled(await add("Seen", "Plain", { criteria }));
    const review = t.attempts.find((a) => a.kind === "review");
    same(t.attachments.map((f) => [f.added_by, f.attempt_id, f.criterion, f.media_type]), [["review", review.id, "It shows the new words", "image/png"]], "pictures");
    const r = await fetch(`${base}/attachments/${t.attachments[0].id}`, { headers: { authorization: `Bearer ${token}` } });
    same([r.status, r.headers.get("content-type")], [200, "image/png"], "the picture");
  },
  async "a review without a picture is handed back and then passes, with no second build"() {
    const criteria = [{ kind: "screen", text: "It shows the new words" }];
    const t = await settled(await add("Forgets the picture", "NO-PICTURE-ONCE", { criteria }));
    same(kinds(t), ["build:ok", "check:ok", "review:work", "review:ok", "merge:ok", "release:ok"], "steps");
    const back = t.attempts[2];
    if (!back.returned || !/has no picture/.test(back.detail)) throw new Error(back.detail);
    same(t.attachments.length, 1, "pictures");
  },
  async "a wrong answer is handed back once with the reasons"() {
    const t = await settled(await add("Bad answer", "BAD-ANSWER-ONCE"));
    same(t.attempts[0].returned && t.attempts[0].outcome, "work", "first");
    if (!/nonsense/.test(t.attempts[0].detail)) throw new Error(t.attempts[0].detail);
    same(t.attempts[1].model, "claude-sonnet-5-6", "it does not raise the model");
  },
  async "independent tickets are built at the same time"() {
    const keys = [];
    for (const n of [1, 2, 3]) keys.push(await add(`Side ${n}`, "SLOW"));
    await until("three at once", async () => (await Promise.all(keys.map(ticket))).every((t) => t.ticket.working_on === "build"), 90);
    for (const k of keys) same((await settled(k)).attempts.filter((a) => a.outcome === "work").length, 0, `${k} failures`);
  },
  async "each product keeps a place of its own"() {
    const both = [await ready(), await product("Count the words")];
    for (const p of both) await until(`${p.key} quiet`, async () => (await get(`/tickets?product=${p.key}`)).every((t) => t.status === "done" || t.type === "epic"));
    await call("PATCH", "/settings", { tickets_at_once: 1 });
    try {
      const keys = [];
      for (const p of both) keys.push((await post("/tickets", { product: p.key, title: "Own place", body: "SLOW", status: "todo" })).key);
      await until("one for each", async () => (await Promise.all(keys.map(ticket))).every((t) => t.ticket.working_on === "build"), 20);
      for (const k of keys) await settled(k);
    } finally {
      await call("PATCH", "/settings", { tickets_at_once: 0 });
    }
  },
  async "two tickets that change the same place both land"() {
    const keys = [await add("Clash 1", "SLOW CLASH"), await add("Clash 2", "SLOW CLASH")];
    const done = [];
    for (const k of keys) done.push(await settled(k));
    const outcomes = done.flatMap((t) => t.attempts.map((a) => a.outcome));
    same([outcomes.filter((o) => o === "conflict").length, outcomes.filter((o) => o === "work").length], [1, 0], "clashes and failures");
    const file = sh(`docker exec ${name}-engine git -C /data/repos/${(await ready()).slug}.git show main:src/shared.ts`);
    for (const k of keys) if (!file.includes(k.replace("-", "_"))) throw new Error(`${k} was lost: ${file}`);
  },
  async "a question stops one ticket and its answer starts it again"() {
    const key = await add("Asks", "ASK");
    const q = await until("the question", async () => (await get("/state")).questions.find((q) => q.ticket_key === key));
    same((await ticket(key)).ticket.status, "needs_you", "status");
    await post(`/questions/${q.id}/answer`, { option: 1 });
    await settled(key);
  },
  async "what is noticed while building is sorted and done without the person"() {
    const p = await ready();
    const key = await add("Notices", "NOTICES");
    // Sorting can start before the ticket has settled, so this watches from the start.
    const sorting = async () => (await get("/state")).products.find((x) => x.key === p.key).sorting;
    await until("it to say that it sorts", sorting);
    await until("it to say that sorting is over", async () => !(await sorting()));
    await settled(key);
    const all = () => get(`/tickets?product=${p.key}&q=Noticed`);
    const find = async (title) => (await all()).find((t) => t.title === title);
    const plain = await until("the plain one built", async () => ((await find("Noticed plain"))?.status === "done" ? find("Noticed plain") : null));
    same(plain.resolution, "done", "plain");
    same([(await find("Noticed again")).resolution, (await find("Noticed untrue")).resolution], ["duplicate", "dropped"], "again and untrue");
    const asked = async (title) => (await get("/state")).questions.find((q) => q.ticket_title === title);
    const [yes, no] = [await until("a question", () => asked("Noticed choice")), await until("another", () => asked("Noticed choice two"))];
    await post(`/questions/${yes.id}/answer`, { option: 0 });
    await post(`/questions/${no.id}/answer`, { option: 1 });
    same((await settled((await find("Noticed choice")).key)).ticket.resolution, "done", "chosen");
    same((await find("Noticed choice two")).resolution, "dropped", "refused");
  },
  async "work noticed again goes into the open ticket instead of a new one"() {
    const p = await product("Show a list of words");
    const title = "Noticed the slow word list";
    const { key: open } = await post("/tickets", { product: p.key, title, status: "todo" });
    await post(`/tickets/${open}/move`, { status: "backlog" });
    const t = await settled((await post("/tickets", { product: p.key, title: "TWICE", status: "todo" })).key);
    const said = (await ticket(open)).comments.map((c) => c.body).join(" ");
    if (!said.includes(`while building ${t.ticket.key}`)) throw new Error(said);
    same((await get(`/tickets?product=${p.key}`)).filter((x) => x.title === title).length, 1, "no second ticket");
    await post(`/tickets/${open}/move`, { status: "done" });
  },
  async "a performance hunt files what it measured as ranked tickets"() {
    // A product of its own: the stand-in finds something only where a ticket says so.
    const p = await product("Show a list of words");
    const refused = async () => post(`/products/${p.key}/hunt`).then(() => "started", (e) => e.code);
    const { key } = await post("/tickets", { product: p.key, title: "SPEEDUP", status: "todo", priority: "highest" });
    await settled(key);
    await until("a finished version", async () => (await get(`/products/${p.key}`)).releases.some((r) => r.released_at));
    await post("/pause");
    try {
      same(await refused(), "started", "the first round");
      same(await refused(), "busy", "a second one meanwhile");
    } finally {
      await post("/resume");
    }
    const found = async () => (await get(`/tickets?product=${p.key}`)).filter((t) => t.labels.includes("10WH"));
    const [t] = await until("its ticket", async () => (await found()).length && found());
    same([(await found()).length, t.title, t.priority], [1, "Replace the slow word list query", "highest"], "the measured one alone");
    const body = (await ticket(t.key)).ticket.body;
    if (!body.startsWith("10WH (10x Win Hunt)") || !body.includes("Today: 900 ms")) throw new Error(body);
    const built = await settled(t.key);
    same([built.ticket.resolution, built.measured.conditions[0].after], ["done", 90], "measured and merged");
    // Two more rounds find nothing new, and the hunt ends by itself.
    const over = await until("the end of the hunt", async () => (await get(`/products/${p.key}`)).events.find((e) => e.kind === "product.hunt_over"));
    if (!over.payload.said.includes("1 speed-up is in.") || !over.payload.said.includes(t.key)) throw new Error(over.payload.said);
    same((await found()).length, 1, "nothing filed again");
  },
  async "a performance hunt starts by itself in its work hours"() {
    const p = await product("Show a list of names");
    await settled((await post("/tickets", { product: p.key, title: "A first change", status: "todo", priority: "highest" })).key);
    await until("a finished version", async () => (await get(`/products/${p.key}`)).releases.some((r) => r.released_at), 200);
    const { settings, products } = await get("/state");
    // Only this one: any other with a finished version would be hunted too.
    const others = products.filter((x) => x.key !== p.key);
    const take = async (on) => {
      for (const x of others) await call("PATCH", `/products/${x.key}`, { hunts_itself: on });
    };
    await take(false);
    try {
      await call("PATCH", "/settings", { hours: { ...settings.hours, hunts: { when: "any" } } });
      // The stand-in finds nothing here, so two rounds end it.
      const events = await until("the end of the hunt", async () => {
        const all = (await get(`/products/${p.key}`)).events;
        return all.some((e) => e.kind === "product.hunt_over") && all;
      }, 200);
      same(events.find((e) => e.kind === "product.hunt_asked").actor, "mandalia", "nobody asked for it");
    } finally {
      await call("PATCH", "/settings", { hours: settings.hours });
      await take(true);
    }
  },
  async "a ticket waits for its work hours and is built on Work now"() {
    await ready();
    const { hours } = (await get("/state")).settings;
    // Chosen hours with none chosen: closed at whatever hour the release runs.
    await call("PATCH", "/settings", { hours: { ...hours, tickets: { when: "chosen", days: [[], [], [], [], [], [], []] } } });
    try {
      const key = await add("Waits for its hours");
      await until("it is said to wait", async () => (await get("/state")).hours.tickets.waiting > 0);
      await new Promise((r) => setTimeout(r, 5000));
      same((await ticket(key)).attempts.length, 0, "no step outside the hours");
      await post("/hours/tickets/now");
      await settled(key);
    } finally {
      await call("PATCH", "/settings", { hours });
    }
  },
  async "a ticket with only a title gets every field"() {
    const p = await ready();
    const { key } = await post("/tickets", { product: p.key, title: "Only a title", status: "backlog" });
    const filled = await until("every field", async () => {
      const t = (await ticket(key)).ticket;
      return t.lacks.length === 0 ? t : null;
    });
    same([filled.status, filled.estimate, filled.body], ["backlog", 2, "Only a title"], "filled and still set aside");
    // Emptying a date hands it back: mandalia's own comes in its place.
    await call("PATCH", `/tickets/${key}`, { due_on: "2099-01-01" });
    await call("PATCH", `/tickets/${key}`, { due_on: null });
    const again = await until("a date of mandalia's own", async () => (await ticket(key)).ticket.due_on);
    same(again === "2099-01-01", false, "the person's date is gone");
  },
  async "a project made elsewhere is taken in with its history and worked on"() {
    const p = await ready();
    const g = `docker exec ${name}-engine git`;
    sh(`${g} clone -q /data/repos/${p.slug}.git /products/elsewhere`);
    const none = await post("/products/adopt", { folder: "nothing", key: "NO", name: "No" }).catch((e) => e);
    same(none.code, "no_project", "refusal");
    const made = await post("/products/adopt", { folder: "elsewhere", key: "ELS", name: "Elsewhere" });
    same(made.main_commit, sh(`${g} -C /products/elsewhere rev-parse main`), "history");
    const { key } = await post("/tickets", { product: "ELS", title: "First here", body: "Plain", status: "todo", priority: "highest" });
    const t = await settled(key);
    same(kinds(t), ["build:ok", "check:ok", "review:ok", "merge:ok", "release:ok"], "steps");
    sh(`${g} -C /products/elsewhere cat-file -e main:src/words/${key}.ts`);
    // Under other letters, the old ones still lead to it.
    await call("PATCH", "/products/ELS", { key: "ELZ" });
    same((await ticket(key)).ticket.key, key.replace("ELS-", "ELZ-"), "the ticket under its new key");
    same((await get("/products/ELS")).product.key, "ELZ", "the product under its old key");
  },
  async "mandalia's own product is the app itself"() {
    const p = await ready();
    const engine = `docker exec ${name}-engine`;
    sh(`${engine} git clone -q /data/repos/${p.slug}.git /products/own`);
    const claim = "sed -i '/schema/a\\  \\x22mandalia\\x22: true,' mandalia.json";
    sh(`${engine} bash -c "cd /products/own && mkdir release && echo 'export default 1;' > release/auto.mjs && ${claim} && git add -A && git -c user.name=t -c user.email=t@localhost commit -qm own"`);
    await post("/products/adopt", { folder: "own", key: "OWN", name: "Own" });
    const { key } = await post("/tickets", { product: "OWN", title: "First of its own", body: "Plain", status: "todo", priority: "highest" });
    same(kinds(await settled(key)), ["build:ok", "check:ok", "review:ok", "merge:ok", "release:ok"], "steps");
    const card = await until("it is the app itself", async () => (await get("/state")).products.find((x) => x.slug === "own" && x.itself));
    same(card.run_state, "running", "state");
    same(sh(`docker ps -a -q --filter name=${name}-app-own`), "", "no copy is left");
    const to = await new Promise((done, failed) => http.get({ host: "127.0.0.1", port, headers: { host: `own.localhost:${port}` } }, (r) => done([r.statusCode, r.headers.location])).on("error", failed));
    same(to[0], 307, "sent on");
    if (!to[1].startsWith("http://localhost:")) throw new Error(`sent to ${to[1]}`);
  },
  async "work that keeps bringing more work comes to an end"() {
    const p = await ready();
    await settled(await add("Digs", "DIGS"));
    const deeper = () => get(`/tickets?product=${p.key}&q=Deeper`);
    const last = await until("the end", async () => { const t = await deeper(); return t.length === 3 && t.filter((x) => x.status === "done").length === 2 && t.find((x) => x.parked); });
    await new Promise((r) => setTimeout(r, 6000));
    same([(await deeper()).length, (await ticket(last.key)).ticket.status], [3, "backlog"], "it stays");
    await post(`/tickets/${last.key}/move`, { status: "done" });
  },
  async "a mistake that comes back in another ticket gets one check"() {
    const p = await ready();
    // The search also finds tickets that only use these words.
    const checks = async () => (await get(`/tickets?product=${p.key}&q=automatic%20check`)).filter((t) => t.title.startsWith("Add an automatic check for "));
    const first = await settled(await add("Mistake 1", "SAME-MISTAKE"));
    same((await checks()).length, 0, "after one ticket");
    const second = await settled(await add("Mistake 2", "SAME-MISTAKE"));
    const [made] = await until("the check", async () => { const t = await checks(); return t.length && t; });
    const body = (await ticket(made.key)).ticket.body;
    for (const k of [first.ticket.key, second.ticket.key]) if (!body.includes(k)) throw new Error(`${k} is not named: ${body}`);
    await settled(made.key);
    if (!(await ticket(made.key)).ticket.body.includes("## The two cases")) throw new Error("sorting lost the cases");
    await settled(await add("Mistake 3", "SAME-MISTAKE"));
    same((await checks()).length, 1, "after three tickets");
  },
  async "a ticket that could never start gets something to see and is finished"() {
    const criteria = [{ kind: "judgement", text: "The words read well", run: null }];
    const key = await add("Only judged", "Plain", { criteria });
    const kept = (await ticket(key)).ticket.criteria.map((c) => [c.kind, c.text]);
    same(kept, [["judgement", "The words read well"], ["screen", "Only judged"]], "criteria");
    same((await settled(key)).ticket.resolution, "done", "finished");
  },
  async "what the person set aside stays there"() {
    const p = await ready();
    const { key } = await post("/tickets", { product: p.key, title: "Aside", status: "backlog" });
    const open = (await post("/tickets", { product: p.key, title: "Not aside", body: "Plain" })).key;
    await settled(open);
    same((await ticket(key)).ticket.status, "backlog", "status");
  },
  async "work that never passes is made simpler once and then set aside"() {
    const key = await add("Never works", "NEVER");
    const aside = async () => { const t = await ticket(key); return t.ticket.status === "backlog" && t; };
    const simpler = (t) => t.comments.filter((c) => c.body.includes("trying a simpler version")).length;
    const t = await until("it to be set aside", aside);
    same([t.ticket.parked, simpler(t)], [true, 1], "set aside after one simpler version");
    const said = t.comments.at(-1).body;
    if (!said.includes("is set aside") || !said.includes("Move it to To do")) throw new Error(said);
    same((await get("/state")).questions.filter((q) => q.ticket_key === key), [], "questions");
    const models = t.attempts.filter((a) => a.kind === "build").map((a) => a.model);
    if (!models.includes("claude-sonnet-5-6") || !models.includes("claude-fable-5-2")) throw new Error(`models: ${models}`);
    await new Promise((r) => setTimeout(r, 6000));
    same((await ticket(key)).attempts.length, t.attempts.length, "it stays");
    await post(`/tickets/${key}/move`, { status: "todo" });
    const again = await until("it to be set aside again", async () => { const x = await aside(); return x && x.attempts.length > t.attempts.length && x; });
    same(simpler(again), 2, "made simpler once more after the person moved it");
    await post(`/tickets/${key}/move`, { status: "done" });
  },
  async "a product's address answers with its picture for the tab"() {
    const p = await ready();
    await until("it to run", async () => (await get("/state")).products.find((x) => x.key === p.key).run_state === "running");
    const type = async (answer) => { const r = await answer; return [r.status, r.headers["content-type"]]; };
    const drawing = [200, "image/svg+xml"];
    same(await type(asPerson(p.slug, "/favicon.ico")), drawing, "at its address");
    same(await type(visit(null, `/api/v1/products/${p.key}/icon`, { authorization: `Bearer ${token}` })), drawing, "for mandalia's own screens");
  },
  async "a renamed product opens at its new address, and its old one leads there"() {
    // One of its own: the others go on using the shared one by its name.
    const p = await product("Show a list of names");
    await until("it to run", async () => (await get("/state")).products.find((x) => x.key === p.key).run_state === "running");
    await call("PATCH", `/products/${p.key}`, { name: "Name Keeper", address: "name-keeper" });
    const old = await visit(p.slug, "/api/health?from=old");
    same([old.status, old.headers.location?.replace(/:\d+\//, "/")], [307, "http://name-keeper.localhost/api/health?from=old"], "the old address");
    same((await asPerson("name-keeper", "/api/health")).status, 200, "the new one, with the app left running");
    await until("the folder under the new name", async () => sh(`docker exec ${name}-engine ls /products`).split("\n").includes("name-keeper"));
  },
  async "stopping one ticket stops only its own work"() {
    const key = await add("Hangs", "HANG");
    const a = await until("it to run", async () => (await ticket(key)).attempts.find((a) => a.state === "running"));
    const box = `${name}-step-${a.id}`;
    await until("its container", async () => sh(`docker ps -q --filter name=${box}`));
    await post(`/tickets/${key}/move`, { status: "done" });
    await until("its container to go", async () => !sh(`docker ps -aq --filter name=${box}`));
    same((await ticket(key)).ticket.resolution, "dropped", "resolution");
    if (!sh(`docker ps -q --filter name=${name}-app-`)) throw new Error("the product was stopped too");
  },
  async "many networks can be made, each with a small range of its own"() {
    // More than Docker's own large ranges allow, which is about 30.
    const parts = Array.from({ length: 220 }, (_, i) => `many-${i}`);
    const nets = parts.map((p) => `${name}-${p}`).join(" ");
    try {
      sh(`docker exec ${name}-engine /target/debug/mandalia networks ${parts.join(" ")}`);
      const ranges = sh(`docker network inspect ${nets} --format "{{(index .IPAM.Config 0).Subnet}}"`).split(/\s+/);
      same([ranges.length, new Set(ranges).size], [220, 220], "networks and different ranges");
      const wrong = ranges.filter((r) => !r.endsWith("/27") || /^(192\.168\.[01]|10\.0\.0)\./.test(r));
      same(wrong, [], "ranges that are large or a home network's");
    } finally {
      sh(`docker network ls -q --filter label=mandalia.name=${name} --filter name=${name}-many-`).split(/\s+/).filter(Boolean).forEach((id) => sh(`docker network rm ${id}`));
    }
  },
  async "a product reads its sources and no others"() {
    const p = await ready();
    const host = "source.stand-in.dev";
    const net = `${name}-stand-in`;
    const label = `--label mandalia.name=${name}`;
    // A stand-in on addresses that count as public: the relay refuses private ones. It answers on port
    // 443 in plain words, as the relay only passes on what goes through. `other` is there too, and is
    // refused only because no list names it.
    sh(`docker network create ${label} --internal --subnet 203.0.113.0/24 ${net}`);
    const serve = "require('net').createServer(c=>c.end('hello from the source')).listen(443)";
    sh(`docker run -d ${label} --name ${name}-source --user 0 --network ${net} --network-alias ${host} --network-alias other.stand-in.dev mandalia/step node -e "${serve}"`);
    // Started anew, the relay holds no list: the engine has to hand it over again.
    sh(`docker network connect ${net} ${name}-relay && docker restart -t 1 ${name}-relay`);
    const read = async (title) => (await settled(await add(title, "FETCH-SOURCE"))).attempts.find((a) => a.kind === "build").detail;
    try {
      const bad = await call("POST", `/products/${p.key}/sources`, { host: "localhost", purpose: "No" }).catch((e) => e);
      same(bad.status, 422, "a bad name");
      await call("POST", `/products/${p.key}/sources`, { host, purpose: "The words to show." });
      same(await read("Reads a source"), "source 200 hello from the source; other 403", "what a step reached");
      await call("DELETE", `/products/${p.key}/sources/${host}`);
      same(await read("Reads no source"), "source 403; other 403", "once removed");

      const key = await add("Asks for a source", "NEEDS-SOURCE");
      const q = await until("the question", async () => (await get("/state")).questions.find((q) => q.ticket_key === key));
      same(q.ask.adds.host, host, "what a yes adds");
      await post(`/questions/${q.id}/answer`, { option: 0 });
      await settled(key);
      const { product: now } = await get(`/products/${p.key}`);
      same([now.sources.map((s) => s.host), now.internet], [[host], true], "after the yes");

      // A running product reads pages that need scripts with the image's own browser. Not tried yet.
      await until("the product to run", async () => (await get(`/products/${p.key}`)).product.run_state === "running");
      const page = "const {chromium}=require('/opt/mandalia/node_modules/playwright-core');(async()=>{const b=await chromium.launch();const p=await b.newPage();await p.setContent('<script>document.write(6*7)</script>');console.log(await p.innerText('body'));await b.close()})()";
      same(sh(`docker exec ${name}-app-${p.slug} node -e "${page}"`), "42", "a page read by the running product");
    } finally {
      await call("DELETE", `/products/${p.key}/sources/${host}`);
      await call("PATCH", `/products/${p.key}`, { internet: false });
      sh(`docker network disconnect -f ${net} ${name}-relay`);
      sh(`docker rm -f ${name}-source`);
      sh(`docker network rm ${net}`);
    }
  },
  async "a library finds the parts a product keeps of its own"() {
    const library = await product("Parts that are looked for");
    await settled(await add("Shares parts with a finder", "MAKES-LIBRARY BRINGS-FINDER", { product: library.key }));
    await until("the library to be released", async () => (await get(`/products/${library.key}`)).libraries.shares);
    const user = await product("Keeps a part of its own");
    await settled(await add("Makes a part of its own", "KEEPS-OWN", { product: user.key }));
    const mine = async () => (await get(`/products/${library.key}`)).libraries.products.find((p) => p.key === user.key);
    const found = await until("the leftover to be found", async () => { const p = await mine(); return p?.leftovers.count === 1 && p; });
    same(found.copy, null, "it does not use the library");
    // A library that is not published cannot be taken in, so no ticket asks for that.
    const title = (t) => t.title.endsWith("instead of own parts");
    same((await get(`/tickets?product=${user.key}`)).filter(title).length, 0, "no ticket");
  },
  async "a library is published as a package, and a change of it gets the next number"() {
    const p = await product("Words that other products build in");
    await settled(await add("Gives out its words", "MAKES-LIBRARY HAS-PACKAGE", { product: p.key }));
    const page = async () => (await get(`/products/${p.key}`)).libraries.package;
    // The newest number, once it is released. A note says why publishing stopped.
    const released = (after) =>
      until(`a release after ${after ?? "the yes"}`, async () => {
        const now = await page();
        if (now.note) throw new Error(now.note);
        return now.published === now.newest && now.published !== after && now;
      }, 600);
    const inGh = (file) => JSON.parse(sh(`docker run --rm --user 1000 --label mandalia.name=${name} -v ${name}-github:/gh mandalia/step cat ${file}`));
    // What the stand-in's repository holds for a number is the file that was packed, with that content.
    const holds = (url, number, word) => {
      const there = `/gh/github${new URL(url).pathname.replace(/\/releases$/, "")}.git`;
      same(inGh(`${there}/stand-in.json`).private, false, "the repository is public");
      const release = inGh(`${there}/releases.json`).find((r) => r.tag_name === `v${number}`);
      const file = `stand-in-words-${number}.tgz`;
      same([release?.draft, release?.assets.map((a) => a.name)], [false, [file, `${file}.sha256`]], `release ${number}`);
      const packed = `/data/packages/${p.slug}/${number}/${file}`;
      same(release.assets[0].digest, `sha256:${sh(`docker exec ${name}-engine sha256sum ${packed}`).split(" ")[0]}`, "the file there");
      const read = (inside) => sh(`docker exec ${name}-engine tar -xzOf ${packed} package/${inside}`);
      same(JSON.parse(read("package.json")).version, number, "the number in the package");
      same(read("word.ts"), `export const shared = "${word}";`, `what ${number} holds`);
    };
    await atRest(p.key);
    const before = await page();
    same([before.publish, before.published], [false, null], "nothing is published before the yes");
    await call("DELETE", "/github");
    try {
      await post("/github/connect");
      await until("connected", async () => (await get("/github")).state === "connected");
      await call("PATCH", `/products/${p.key}`, { github: true });
      // What the page's dialog sends for "The whole product" and "Publish it".
      await call("PATCH", `/products/${p.key}`, { publish_package: true, package_only: false });
      const first = await released(null);
      holds(first.url, first.published, "petal");
      const change = await add("Changes its words", "CHANGES-LIBRARY", { product: p.key });
      await settled(change);
      await atRest(p.key);
      const next = await released(first.published);
      const higher = next.published.localeCompare(first.published, "en", { numeric: true }) > 0;
      same(higher, true, `${next.published} comes after ${first.published}`);
      holds(next.url, next.published, change);
      holds(next.url, first.published, "petal");
    } finally {
      await call("PATCH", `/products/${p.key}`, { publish_package: false });
      await call("DELETE", "/github");
    }
  },
  async "a running step can still reach Claude after an update"() {
    const key = await add("Updated meanwhile", "HANG");
    const a = await until("it to run", async () => (await ticket(key)).attempts.find((a) => a.state === "running"));
    const net = `${name}-step-${a.id}`;
    const joined = () => sh(`docker network inspect ${net}`).includes(`${name}-relay`);
    await until("the relay beside it", async () => joined());
    // Which of the two the kernel ends first when memory runs out.
    const standing = (box) => until(`${box} to be there`, async () => sh(`docker inspect ${box} --format "{{.HostConfig.OomScoreAdj}}"`));
    same(await standing(net), "1000", "the step's standing");
    same(await standing(`${name}-app-${(await ready()).slug}`), "0", "the app's standing");
    sh(`docker network disconnect ${net} ${name}-relay && docker restart -t 1 ${name}-engine`);
    await until("the relay beside it again", async () => joined(), 30);
    await until("the engine to answer", () => get("/state"), 30);
    await post(`/tickets/${key}/move`, { status: "done" });
  },
  async "a product stays open when mandalia is made anew"() {
    const p = await ready();
    // A version written between the two looks at the app would start it anew.
    await atRest(p.key, async () => {
      const s = (await get("/state")).products.find((x) => x.key === p.key);
      return s.open === 0 && s.run_state === "running";
    });
    const open = async () => (await asPerson(p.slug)).status;
    const app = `${name}-app-${p.slug}`;
    const started = () => sh(`docker inspect ${app} --format "{{.Id}} {{.State.StartedAt}}"`);
    same(await open(), 200, "before");
    const before = started();
    sh(`docker network disconnect ${app} ${name}-engine && docker restart -t 1 ${name}-engine`);
    await until("the engine to answer", () => get("/state"), 30);
    // At once, with no waiting: the network is joined before the engine serves.
    same(await open(), 200, "after");
    same(started(), before, "the product's container");
  },
  async "the engine is killed in the middle and the work still finishes once"() {
    const key = await add("Survives", "Plain");
    for (const step of ["build", "check", "review", "merge", "release"]) {
      await until(step, async () => (await ticket(key)).attempts.some((a) => a.kind === step));
      sh(`docker kill ${name}-engine && docker start ${name}-engine`);
    }
    const t = await settled(key);
    const merges = sh(`docker exec ${name}-engine git -C /data/repos/${(await ready()).slug}.git log --oneline --merges --grep="^${key}:" main`).split("\n");
    same(merges.length, 1, "merges");
    same(t.attempts.filter((a) => a.outcome === "work").length, 0, "failures held against it");
  },
  async "a usage limit waits for its reset and is nobody's fault"() {
    const key = await add("Limited", "LIMIT");
    const a = await until("the limit", async () => (await ticket(key)).attempts.find((a) => a.outcome === "usage"));
    if (!(await get("/state")).paused_until) throw new Error("nothing says how long it waits");
    same(a.fingerprint, null, "fault");
    await post(`/tickets/${key}/move`, { status: "done" });
    await until("the pause to end", async () => !(await get("/state")).paused_until);
  },
  async "tickets cannot wait for each other"() {
    const p = await ready();
    const mk = async (t) => (await post("/tickets", { product: p.key, title: t, status: "backlog" })).key;
    const [a, b] = [await mk("A"), await mk("B")];
    await post(`/tickets/${a}/links`, { to: b, kind: "depends_on" });
    const e = await post(`/tickets/${b}/links`, { to: a, kind: "depends_on" }).catch((e) => e);
    same(e.code, "cycle", "refusal");
    if (!e.message.includes(a) || !e.message.includes(b)) throw new Error(e.message);
  },
  async "dropping a ticket asks about the one that waits for it"() {
    const p = await ready();
    const a = (await post("/tickets", { product: p.key, title: "Gone", status: "backlog" })).key;
    const b = (await post("/tickets", { product: p.key, title: "Waits", status: "todo", depends_on: [a] })).key;
    same((await ticket(b)).ticket.waits_for, [a], "waits");
    await post(`/tickets/${a}/move`, { status: "done", resolution: "dropped" });
    const q = await until("the question", async () => (await get("/state")).questions.find((q) => q.ticket_key === b));
    await post(`/questions/${q.id}/answer`, { option: 1 });
    same((await ticket(b)).ticket.resolution, "dropped", "resolution");
  },
  async "a product the person stopped stays stopped when it gets a version number"() {
    // A product of its own: it is stopped here.
    const p = await product("Show a list of colors");
    await until("its first tickets", async () => (await get(`/tickets?product=${p.key}`)).every((t) => t.status === "done"));
    await atRest(p.key);
    const finished = async () => (await get(`/products/${p.key}`)).releases.filter((r) => r.released_at).length;
    const before = await finished();
    const { key } = await post("/tickets", { product: p.key, title: "Plain", status: "todo", priority: "highest" });
    await settled(key);
    // Before the version's checks are over, as a rule: they take longer than this.
    await post(`/products/${p.key}/stop`);
    await until("its number", async () => (await finished()) > before);
    await atRest(p.key);
    const card = async () => (await get("/state")).products.find((x) => x.key === p.key);
    same((await card()).run_state, "stopped", "after its version");
    const released = (await get(`/products/${p.key}`)).product.released_commit;
    await post(`/products/${p.key}/start`);
    same([(await card()).run_state, (await asPerson(p.slug)).status], ["running", 200], "after Start");
    same((await get(`/products/${p.key}`)).product.released_commit, released, "Start opens the numbered one");
  },
  async "an edit made on an old version is refused"() {
    const p = await ready();
    const t = await post("/tickets", { product: p.key, title: "Edited", status: "backlog" });
    await call("PATCH", `/tickets/${t.key}`, { version: t.version, title: "One" });
    const e = await call("PATCH", `/tickets/${t.key}`, { version: t.version, title: "Two" }).catch((e) => e);
    same([e.status, e.code], [409, "stale"], "refusal");
  },
  async "a finished change can be taken back"() {
    const key = await add("To undo");
    await settled(key);
    const u = await post(`/tickets/${key}/undo`);
    const t = await settled(u.key);
    same(t.attempts.reduce((n, a) => n + a.tokens_out, 0), 0, "Claude was needed for it");
    const files = sh(`docker exec ${name}-engine git -C /data/repos/${(await ready()).slug}.git ls-tree -r --name-only main`);
    if (files.includes(`words/${key}.ts`)) throw new Error("the change is still there");
  },
  async "changes made by hand in the folder are joined in"() {
    const p = await ready();
    const g = `docker exec ${name}-engine git -c user.name=me -c user.email=me@x -C /products/${p.slug}`;
    await until("a clean folder", async () => sh(`${g} status --porcelain`) === "" && sh(`${g} rev-parse HEAD`) === sh(`docker exec ${name}-engine git -C /data/repos/${p.slug}.git rev-parse main`));
    sh(`docker exec ${name}-engine sh -c "echo mine > /products/${p.slug}/mine.txt"`);
    sh(`${g} add -A`);
    sh(`${g} commit -qm mine`);
    await settled(await add("After mine"));
    sh(`docker exec ${name}-engine git -C /data/repos/${p.slug}.git show main:mine.txt`);
  },
  async "a change made by hand while a ticket finishes is kept beside it"() {
    const p = await ready();
    const g = `docker exec ${name}-engine git -c user.name=me -c user.email=me@x -C /products/${p.slug}`;
    const r = `docker exec ${name}-engine git -C /data/repos/${p.slug}.git`;
    await until("a clean folder", async () => sh(`${g} status --porcelain`) === "" && sh(`${g} rev-parse HEAD`) === sh(`${r} rev-parse main`));
    sh(`docker exec ${name}-engine sh -c "echo later > /products/${p.slug}/later.txt"`);
    const first = await add("Beside an unsaved change");
    await settled(first);
    sh(`${g} add -A`);
    sh(`${g} commit -qm later`);
    const second = await add("After the saved change");
    await settled(second);
    const wanted = ["later.txt", `src/words/${first}.ts`, `src/words/${second}.ts`];
    for (const [where, git, at] of [["main", r, "main"], ["the folder", g, "HEAD"]]) {
      const files = sh(`${git} ls-tree -r --name-only ${at}`).split("\n");
      same(wanted.filter((f) => !files.includes(f)), [], `missing in ${where}`);
    }
  },
  async "a break made by hand is repaired once, and no ticket is blamed for it"() {
    const p = await ready();
    const g = `docker exec ${name}-engine git -c user.name=me -c user.email=me@x -C /products/${p.slug}`;
    await until("a finished product", async () => (await get("/state")).products.find((x) => x.key === p.key).open === 0);
    await until("a clean folder", async () => sh(`${g} status --porcelain`) === "" && sh(`${g} rev-parse HEAD`) === sh(`docker exec ${name}-engine git -C /data/repos/${p.slug}.git rev-parse main`));
    command(`docker exec -i ${name}-engine sh -c "cat > /products/${p.slug}/src/broken.ts"`, { input: '// petal: written by the test\nexport const broken: number = "no";\n' });
    sh(`${g} add -A`);
    sh(`${g} commit -qm broken`);
    const keys = [await add("Beside the break 1", "SLOW"), await add("Beside the break 2", "SLOW")];
    for (const k of keys) {
      const t = await settled(k);
      same([t.ticket.resolution, t.attempts.filter((a) => a.outcome === "work").length], ["done", 0], `${k} is not blamed`);
    }
    const repairs = await get(`/tickets?product=${p.key}&label=repairs-main`);
    same(repairs.map((r) => r.resolution), ["done"], "one repair");
  },
  async "a product's own timed job runs with its data"() {
    const p = await ready();
    const g = `docker exec ${name}-engine git -c user.name=me -c user.email=me@x -C /products/${p.slug}`;
    await until("a finished product", async () => (await get("/state")).products.find((x) => x.key === p.key).open === 0);
    await until("a clean folder", async () => sh(`${g} rev-parse HEAD`) === sh(`docker exec ${name}-engine git -C /data/repos/${p.slug}.git rev-parse main`));
    const m = JSON.parse(sh(`docker exec ${name}-engine cat /products/${p.slug}/mandalia.json`));
    m.schedules = [{ name: "tick", cron: "* * * * *", command: "date >> /data/ticks; cat /data/ticks" }];
    command(`docker exec -i ${name}-engine sh -c "cat > /products/${p.slug}/mandalia.json"`, { input: laidOut(m) });
    sh(`${g} commit -qam timer`);
    await settled(await add("After the timer", "Plain"));
    const ran = await until("the job", async () => (await get(`/products/${p.key}`)).schedules.find((s) => s.last_run_at));
    same(ran.last_ok, true, ran.last_output);
  },
  async "a product's own check files one ticket for what is waiting"() {
    const p = await ready();
    const g = `docker exec ${name}-engine git -c user.name=me -c user.email=me@x -C /products/${p.slug}`;
    await until("a finished product", async () => (await get("/state")).products.find((x) => x.key === p.key).open === 0);
    await until("a clean folder", async () => sh(`${g} rev-parse HEAD`) === sh(`docker exec ${name}-engine git -C /data/repos/${p.slug}.git rev-parse main`));
    const m = JSON.parse(sh(`docker exec ${name}-engine cat /products/${p.slug}/mandalia.json`));
    const files_ticket = { title: "Describe the new cards", body: "Plain", criteria: [{ kind: "judgement", text: "Each card has a line." }], limit: 2 };
    m.schedules = [{ name: "cards", cron: "* * * * *", command: `echo '["A-1","no!","A-2","A-3"]' > "$WANTED_FILE"`, files_ticket }];
    command(`docker exec -i ${name}-engine sh -c "cat > /products/${p.slug}/mandalia.json"`, { input: laidOut(m) });
    sh(`${g} commit -qam cards`);
    await settled(await add("After the check", "Plain"));
    const filed = async () => (await get(`/tickets?product=${p.key}`)).filter((t) => t.reporter === "check");
    const [t] = await until("the check's ticket", async () => (await filed()).length > 0 && filed());
    for (const words of ["A-1\nA-2\n", "listed here: 1.", "length: 1."]) same(t.body.includes(words), true, t.body);
    await settled(t.key);
    const check = (await get(`/products/${p.key}`)).schedules.find((s) => s.name === "cards");
    same([check.found, check.dropped, check.ticket, (await filed()).length], [3, 1, t.key, 1], "what the check says");
    await call("PATCH", `/schedules/${check.id}`, { enabled: false });
  },
  async "a product gets its key, and what it prints is kept without it"() {
    const p = await product("Show words on a page WITH-KEY");
    const g = `docker exec ${name}-engine git -c user.name=me -c user.email=me@x -C /products/${p.slug}`;
    const open = async () => (await get("/state")).products.find((x) => x.key === p.key).open === 0;
    await until("a finished product", open);
    await until("a clean folder", async () => sh(`${g} rev-parse HEAD`) === sh(`docker exec ${name}-engine git -C /data/repos/${p.slug}.git rev-parse main`));
    const value = ["made", "up", "value"].join("-");
    await post(`/products/${p.key}/keys/STAND_IN_KEY`, { value });
    const m = JSON.parse(sh(`docker exec ${name}-engine cat /products/${p.slug}/mandalia.json`));
    m.schedules = [{ name: "say", cron: "* * * * *", command: 'echo "key is $STAND_IN_KEY, length ${#STAND_IN_KEY}"' }];
    command(`docker exec -i ${name}-engine sh -c "cat > /products/${p.slug}/mandalia.json"`, { input: laidOut(m) });
    sh(`${g} commit -qam key`);
    const t = await settled((await post("/tickets", { product: p.key, title: "After the key", body: "Plain", status: "todo" })).key);
    const ran = await until("the job", async () => (await get(`/products/${p.key}`)).schedules.find((s) => s.last_run_at));
    same(ran.last_output.trim(), `key is [key], length ${value.length}`, "what the job said");
    const detail = await get(`/products/${p.key}`);
    if (JSON.stringify([detail, t]).includes(value)) throw new Error("an answer holds the key");
    const env = JSON.parse(sh(`docker inspect ${name}-app-${p.slug}`))[0].Config.Env;
    same(env.includes(`STAND_IN_KEY=${value}`), true, "the running product has its key");
  },
  async "a product that asks for more is given it, and starts with or without a graphics card"() {
    const p = await ready();
    const g = `docker exec ${name}-engine git -c user.name=me -c user.email=me@x -C /products/${p.slug}`;
    await until("a finished product", async () => (await get("/state")).products.find((x) => x.key === p.key).open === 0);
    await until("a clean folder", async () => sh(`${g} rev-parse HEAD`) === sh(`docker exec ${name}-engine git -C /data/repos/${p.slug}.git rev-parse main`));
    const before = sh(`docker exec ${name}-engine cat /products/${p.slug}/mandalia.json`);
    const m = JSON.parse(before);
    Object.assign(m.run, { processors: 2, memory_gb: 2, graphics_card: true });
    command(`docker exec -i ${name}-engine sh -c "cat > /products/${p.slug}/mandalia.json"`, { input: laidOut(m) });
    sh(`${g} commit -qam more`);
    await settled(await add("After asking for more", "Plain"));
    const app = await until("the app with more", async () => {
      const c = JSON.parse(sh(`docker inspect ${name}-app-${p.slug}`))[0];
      return c.State.Running && c.HostConfig.NanoCpus === 2e9 && c;
    });
    same(app.HostConfig.Memory, 2 * 2 ** 30, "memory");
    // Which of the two depends on the computer the test runs on.
    const card = app.Config.Env.find((e) => e.startsWith("GRAPHICS_CARD="));
    if (!["GRAPHICS_CARD=0", "GRAPHICS_CARD=1"].includes(card)) throw new Error(`the app was not told: ${card}`);
    same([app.Config.User, app.HostConfig.CapDrop, app.HostConfig.SecurityOpt], ["1000:1000", ["ALL"], ["no-new-privileges"]], "protections");
  },
  async "a published number reaches a product and installs"() {
    const library = await product("Words that arrive by their number");
    await settled(await add("Gives out its words", "MAKES-LIBRARY HAS-PACKAGE", { product: library.key }));
    // Made, and their packages installed, before github.com is a stand-in: Petal comes from there too,
    // and after this it is in npm's cache.
    const user = await product("Builds in the words of another");
    await settled(await add("A first change", "Plain", { product: user.key }));
    await atRest(library.key);
    // One that still holds a copy of what the library shares, as from before libraries were packages.
    const engine = `docker exec ${name}-engine`;
    const old = "small-copy";
    const claim = `sed -i '/schema/a\\  \\x22libraries\\x22: [\\x22${library.slug}\\x22],' mandalia.json`;
    sh(`${engine} git clone -q /data/repos/${user.slug}.git /products/${old}`);
    sh(`${engine} git clone -q /data/repos/${library.slug}.git /tmp/${old}-from`);
    sh(`${engine} bash -c "cd /products/${old} && mkdir vendor && cp -r /tmp/${old}-from/petal vendor/${library.slug} && ${claim} && git add -A && git -c user.name=t -c user.email=t@t commit -qm copy"`);
    await post("/products/adopt", { folder: old, key: "CPY", name: "Small Copy" });

    // github.com for the relay alone, on addresses that count as public. It hands out a release's file when
    // the stand-in for GitHub's program has that release, with the content it was given.
    const net = `${name}-releases`;
    const label = `--label mandalia.name=${name}`;
    const server = `${name}-github-com`;
    const tls = `-v ${name}-tls:/tls`;
    const serve = String.raw`const fs = require("node:fs");
const { createHash } = require("node:crypto");
const key = fs.readFileSync("/tls/key.pem");
const cert = fs.readFileSync("/tls/cert.pem");
require("node:https").createServer({ key, cert }, (q, a) => {
  let body;
  try {
    const [, repo, slug, tag, file] = /^\/([\w-]+\/([\w-]+))\/releases\/download\/(v[\d.]+)\/([\w.-]+)$/.exec(q.url);
    const releases = JSON.parse(fs.readFileSync("/gh/github/" + repo + ".git/releases.json"));
    const asset = releases.find((r) => r.tag_name === tag && !r.draft).assets.find((x) => x.name === file);
    const packed = fs.readFileSync("/data/packages/" + slug + "/" + tag.slice(1) + "/" + file);
    if (asset.digest === "sha256:" + createHash("sha256").update(packed).digest("hex")) body = packed;
  } catch {}
  a.statusCode = body ? 200 : 404;
  console.log(a.statusCode + " " + q.url);
  a.end(body);
}).listen(443);
`;
    const packed = (number) => `/data/packages/${library.slug}/${number}/stand-in-words-${number}.tgz`;
    const address = (p) => `${p.url}/download/v${p.published}/stand-in-words-${p.published}.tgz`;
    const lockEntry = (slug) => Object.entries(JSON.parse(sh(`${engine} git -C /data/repos/${slug}.git show main:package-lock.json`)).packages).find(([at]) => at.endsWith("/stand-in-words"))?.[1] ?? {};
    const updates = async (key) => (await get(`/tickets?product=${key}`)).filter((t) => /^Update .* to the latest version$/.test(t.title));
    const update = async (key, nth) => {
      const all = await until(`update ${nth} of ${key}`, async () => {
        const found = await updates(key);
        return found.length >= nth && found;
      });
      return settled(all.map((t) => t.key).sort((x, y) => x.split("-")[1] - y.split("-")[1])[nth - 1]);
    };
    const page = async () => (await get(`/products/${library.key}`)).libraries.package;
    const released = (after) =>
      until(`a release after ${after ?? "the yes"}`, async () => {
        const now = await page();
        if (now.note) throw new Error(now.note);
        return now.published === now.newest && now.published !== after && now;
      }, 600);
    await call("DELETE", "/github");
    try {
      sh(`docker network create ${label} --internal --subnet 198.51.100.0/24 ${net}`);
      sh(`docker volume create ${label} ${name}-tls`);
      sh(`docker run --rm ${label} ${tls} postgres:18.7-trixie openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj /CN=github.com -keyout /tls/key.pem -out /tls/cert.pem`);
      command(`docker run --rm -i ${label} --user 0 ${tls} mandalia/step sh -c "cat > /tls/serve.js"`, { input: serve });
      sh(`docker run -d ${label} --name ${server} --user 0 --network ${net} --network-alias github.com ${tls} -v ${name}-github:/gh:ro -v ${name}-data:/data:ro mandalia/step node /tls/serve.js`);
      sh(`docker network connect ${net} ${name}-relay`);

      await post("/github/connect");
      await until("connected", async () => (await get("/github")).state === "connected");
      await call("PATCH", `/products/${library.key}`, { github: true });
      await call("PATCH", `/products/${library.key}`, { publish_package: true, package_only: false });
      const first = await released(null);

      // The copy is moved: the check says it is still a copy, and a builder takes the package instead.
      same(kinds(await update("CPY", 1)), ["check:work", "build:ok", "check:ok", "review:ok", "merge:ok", "release:ok"], "the move");
      same([lockEntry(old).version, lockEntry(old).resolved], [first.published, address(first)], "what it moved to");
      same(sh(`${engine} git -C /data/repos/${old}.git ls-tree -r --name-only main -- vendor`), "", "no copy is left");
      await settled(await add("Takes the words", `ADDS-PACKAGE ${address(first)}`, { product: user.key }));
      same(lockEntry(user.slug).version, first.published, "what the product builds in");

      await settled(await add("Changes its words", "CHANGES-LIBRARY", { product: library.key }));
      await atRest(library.key);
      const next = await released(first.published);
      const sum = sh(`${engine} sha256sum ${packed(next.published)}`).split(" ")[0];
      // npm checks what it fetches against this, so a file with other content does not install.
      const entry = { version: next.published, resolved: address(next), integrity: `sha256-${Buffer.from(sum, "hex").toString("base64")}` };
      // No builder and no review: mandalia raises the number, and the checks install it.
      for (const [key, slug, nth] of [[user.key, user.slug, 1], ["CPY", old, 2]]) {
        same(kinds(await update(key, nth)), ["check:ok", "merge:ok", "release:ok"], `the update of ${key}`);
        const { version, resolved, integrity } = lockEntry(slug);
        same({ version, resolved, integrity }, entry, `the lock entry of ${key}`);
        await atRest(key);
      }
      const fetched = sh(`docker logs ${server}`);
      if (!fetched.includes(`200 ${new URL(entry.resolved).pathname}`)) throw new Error(`the newer number was not fetched from its release address: ${fetched}`);
    } finally {
      await call("PATCH", `/products/${library.key}`, { publish_package: false });
      await call("DELETE", "/github");
      // Each is tried, so that one that was never made hides no failure.
      for (const c of [`network disconnect -f ${net} ${name}-relay`, `rm -f ${server}`, `network rm ${net}`, `volume rm ${name}-tls`]) {
        try {
          sh(`docker ${c}`);
        } catch {}
      }
    }
  },
  async "a product gets tools of its own, and a package that does not exist is named to its builder"() {
    const p = await ready();
    const t = await settled(await add("Needs a tool", "NEEDS-TOOLS"), 900);
    const back = t.attempts.find((a) => a.fingerprint?.startsWith("tools:"));
    if (!back?.detail.includes("no-such-package")) throw new Error(`the package was not named: ${back?.detail}`);
    same(t.attempts.filter((a) => a.outcome === "work").length, 0, "failed tries");
    await until("the product to run", async () => (await get(`/products/${p.key}`)).product.run_state === "running", 300);
    const image = sh(`docker inspect ${name}-app-${p.slug} --format "{{.Config.Image}}"`);
    if (!image.startsWith(`${name}-tools:`)) throw new Error(`the app runs on ${image}`);
    same(sh(`docker run --rm --label mandalia.name=${name} ${image} sh -c "id -u && jq --version >/dev/null"`), "1000", "the image");
  },
  async "the phone is connected through a container of its own, serves every product and is disconnected"() {
    const p = await ready();
    const own = `${name}-tailscale`;
    const inside = (c) => sh(`docker exec ${own} ${c}`);
    const now = () => get("/phone");
    const inState = (state) => until(state, async () => (await now()).state === state && now());
    // The pinned version is there to be had, with the two programs mandalia calls.
    const image = /IMAGE: &str = "([^"]+)"/.exec(readFileSync(new URL("../crates/engine/src/tailscale.rs", import.meta.url), "utf8"))[1];
    for (const program of ["tailscaled", "tailscale"]) sh(`docker run --rm --label mandalia.name=${name} --entrypoint ${program} ${image} --version`);
    try {
      await post("/phone/connect");
      await until("Tailscale's page to sign in at", async () => (await now()).state === "sign_in" && (await now()).link);
      const [made] = JSON.parse(sh(`docker inspect ${own}`));
      same([made.Config.Labels["mandalia.name"], made.HostConfig.RestartPolicy.Name, Object.keys(made.NetworkSettings.Networks)], [name, "unless-stopped", [`${name}-core`]], "how it runs");
      same([made.HostConfig.PortBindings ?? {}, made.Mounts.map((m) => m.Name)], [{}, [own]], "no port, no socket");
      inside("touch /tmp/signed-in");
      same((await inState("connected")).address, "https://mandalia.tail1234.ts.net", "address");
      same(JSON.parse(inside("cat /tmp/served.json"))[String(10000 + p.id)], `http://${name}-engine:7700`, "served");
      // The engine lets in only the login the stand-in signs in with, to the letter.
      const login = /LoginName: "([^"]+)"/.exec(readFileSync(new URL("../images/step/scripted-tailscale.mjs", import.meta.url), "utf8"))[1];
      // From the container, with the person's name, the engine answers at that address. An answer
      // nothing reads would keep node running.
      const ask = `require('http').get({host:'${name}-engine',port:7700,path:'/api/v1/state',headers:{host:'mandalia.tail1234.ts.net','tailscale-user-login':'${login}'},timeout:10000},r=>{r.resume();console.log(r.statusCode)}).on('timeout',()=>process.exit(1)).on('error',e=>{console.log(e.message);process.exit(1)})`;
      same(inside(`node -e "${ask}"`), "200", "from the phone");
      sh(`docker restart ${name}-engine`);
      await until("it to be there after a restart", async () => (await now()).state === "connected");
    } finally {
      await call("DELETE", "/phone");
    }
    same([(await now()).state, sh(`docker ps -aq --filter name=${own}`), sh(`docker volume ls -q --filter name=${own}`)], ["off", "", ""], "disconnected");
  },
  async "a GitHub account is connected, asked where to put things only with organizations, and disconnected"() {
    const hook = (c) => {
      sh(`docker volume create --label mandalia.name=${name} ${name}-github`);
      sh(`docker run --rm --user 0 --label mandalia.name=${name} -v ${name}-github:/gh mandalia/step sh -c "${c}"`);
    };
    const now = () => get("/github");
    const inState = (state) => until(state, async () => (await now()).state === state && now());
    await call("DELETE", "/github");
    hook("rm -f /gh/orgs; touch /gh/hold");
    try {
      await post("/github/connect");
      const asked = await inState("waiting");
      same([asked.link, asked.code], ["https://github.com/login/device", "ABCD-1234"], "sign-in");
    } finally {
      hook("rm -f /gh/hold");
    }
    const alone = await inState("connected");
    same([alone.account, alone.places, alone.place], ["test-person", ["test-person"], "test-person"], "without an organization");
    same((await get("/state")).github.connected, true, "state");
    await call("DELETE", "/github");
    same([(await now()).state, (await get("/state")).github.connected], ["idle", false], "disconnected");
    hook("echo test-club > /gh/orgs");
    await post("/github/connect");
    const choose = await inState("choose_place");
    same([choose.places, (await get("/state")).github.connected], [["test-person", "test-club"], false], "with an organization");
    await post("/github/place", { place: "test-club" });
    same((await now()).place, "test-club", "chosen");
    sh(`docker restart ${name}-engine`);
    await until("it to be there after a restart", async () => (await now()).state === "connected" && (await now()).place === "test-club");
    hook("touch /gh/rejected");
    try {
      sh(`docker restart ${name}-engine`);
      const out = await inState("failed");
      if (!out.message.includes("signed you out")) throw new Error(out.message);
    } finally {
      hook("rm -f /gh/rejected /gh/orgs");
      await call("DELETE", "/github");
    }
  },
  async "every product gets one private repository on GitHub that follows it, and a key is held back"() {
    const p = await ready();
    const product = async () => (await get(`/products/${p.key}`)).product;
    const git = (repo, args) => sh(`docker run --rm --user 1000 --label mandalia.name=${name} -v ${name}-github:/gh mandalia/step git -C ${repo} ${args}`);
    // The first sending is compared with main, so no version may move that meanwhile.
    await atRest(p.key);
    await call("DELETE", "/github");
    await post("/github/connect");
    await until("connected", async () => (await get("/github")).state === "connected");
    const sent = await until("the first sending", async () => (await product()).github_sent_at && product());
    same(sent.github_url, `https://github.com/test-person/${p.slug}`, "address");
    const there = `/gh/github/test-person/${p.slug}.git`;
    const ours = () => sh(`docker exec ${name}-engine git -C /data/repos/${p.slug}.git rev-parse main`);
    same(git(there, "rev-parse main"), ours(), "what was sent");
    await settled(await add("Goes to GitHub"));
    await until("GitHub to follow", async () => git(there, "rev-parse main") === ours());
    // A key that a change brings: built from two parts, so that no search finds it in this file.
    const key = "ghp_" + "Ab1".repeat(12);
    const folder = `/products/${p.slug}`;
    await atRest(p.key, async () => git(there, "rev-parse main") === ours());
    sh(`docker exec ${name}-engine sh -c "echo ${key} > ${folder}/key.txt && git -C ${folder} add -A && git -C ${folder} -c user.name=me -c user.email=me@example.com commit -qm key"`);
    await settled(await add("Takes the folder in"));
    const q = await until("the question", async () => (await get("/state")).questions.find((q) => q.kind === "github"));
    if (!q.ask.text.includes("key.txt") || q.ask.text.includes(key)) throw new Error(q.ask.text);
    // Not "main is unchanged": a finished version moves it some seconds after its ticket, and is sent.
    same(git(there, "log --all --full-history --format=%H -- key.txt"), "", "the key was not sent");
    await post(`/questions/${q.id}/answer`, { option: 0 });
    same((await product()).github, false, "switched off");
    await call("PATCH", `/products/${p.key}`, { github: true });
    const again = await until("asked again", async () => (await get("/state")).questions.find((q) => q.kind === "github"));
    await post(`/questions/${again.id}/answer`, { option: 1 });
    await until("it to be sent", async () => git(there, "rev-parse main") === ours());
    git(there, "cat-file -e main:key.txt");
    await call("DELETE", "/github");
  },
  async "changes made on GitHub come in only after a yes, are checked, and sending goes on"() {
    const p = await ready();
    const product = async () => (await get(`/products/${p.key}`)).product;
    const inGh = (c) => sh(`docker run --rm --user 1000 --label mandalia.name=${name} -v ${name}-github:/gh mandalia/step sh -c "${c}"`);
    await call("DELETE", "/github");
    await post("/github/connect");
    await until("connected", async () => (await get("/github")).state === "connected");
    await call("PATCH", `/products/${p.key}`, { github: true });
    const ours = () => sh(`docker exec ${name}-engine git -C /data/repos/${p.slug}.git rev-parse main`);
    const full = (await until("the repository", async () => (await product()).github_url && product())).github_url.replace("https://github.com/", "");
    const there = `/gh/github/${full}.git`;
    const theirs = () => inGh(`git -C ${there} rev-parse main`);
    await until("GitHub to follow", async () => theirs() === ours());
    // Someone else changes a file there, and then a ticket finishes here. A version sent in between would
    // have their push refused.
    await atRest(p.key, async () => theirs() === ours());
    inGh(`git clone -q ${there} /tmp/w && cd /tmp/w && echo theirs > theirs.txt && git add -A && git -c user.name=Ann -c user.email=a@example.com commit -qm theirs && git push -q origin main`);
    const changed = theirs();
    await settled(await add("Beside a change on GitHub"));
    const q = await until("the question", async () => (await get("/state")).questions.find((q) => q.kind === "github"));
    same([q.ask.options.map((o) => o.label), q.why], [["Bring them in", "Not now"], "1 change was made there, by Ann, in theirs.txt."], "question");
    same([theirs(), ours() === changed], [changed, false], "nothing moved without a yes");
    await post(`/questions/${q.id}/answer`, { option: 0 });
    const check = await until("its ticket", async () => (await get(`/tickets?product=${p.key}&label=from-github`))[0]);
    const done = await settled(check.key);
    same(kinds(done), ["check:ok", "merge:ok", "release:ok"], "steps");
    // The version with the change is written after its ticket, and moves main before it runs.
    await atRest(p.key);
    same((await product()).released_commit, ours(), "what runs");
    await until("sending to go on", async () => theirs() === ours());
    sh(`docker exec ${name}-engine git -C /data/repos/${p.slug}.git show main:theirs.txt`);
    await call("DELETE", "/github");
  },
  async "a website is published only after a yes, and through the person's own sign-in"() {
    const p = await product("WEBSITE for a bakery");
    await until("a finished website", async () => (await get("/state")).products.find((x) => x.key === p.key).released_commit);
    const own = await ready();
    same((await post(`/products/${own.key}/publish`).catch((e) => e)).code, "not_public", "an app");
    // An earlier scenario may have signed in, and may still show what it published.
    publisher("rm -f /pub/signed-in");
    await call("DELETE", "/publishing");
    await post(`/products/${p.key}/publish`);
    const s = await get("/state");
    const q = s.questions.find((q) => q.kind === "publish" && q.product_id === p.id);
    same(s.publishing, null, "nothing happens before the yes");
    await post(`/questions/${q.id}/answer`, { option: 0 });
    const asked = await until("the sign-in", async () => (await get("/state")).publishing?.code && (await get("/state")).publishing);
    same([asked.link, asked.code], ["https://dash.cloudflare.com/oauth2/device/verify", "niaL9h9k"], "sign-in");
    const done = await until("it to be published", async () => (await get("/state")).publishing.state === "done" && (await get("/state")).publishing);
    same(done.message, "https://test-site.pages.dev", "address");
    await call("PATCH", `/products/${p.key}`, { publish_auto: true });
    await call("DELETE", "/publishing");
    const key = (await post("/tickets", { product: p.key, title: "More", body: "Plain", status: "todo", priority: "highest" })).key;
    await settled(key);
    await until("the change to be published by itself", async () => (await get("/state")).publishing?.state === "done");
  },
  async "an artifact is published only after a yes, and updated at the same address"() {
    const p = await product("ARTIFACT for a tip calculator");
    await until("a finished artifact", async () => (await get("/state")).products.find((x) => x.key === p.key).released_commit);
    // An earlier scenario may still show what it published.
    await call("DELETE", "/publishing");
    await post(`/products/${p.key}/publish`);
    const s = await get("/state");
    const q = s.questions.find((q) => q.kind === "publish" && q.product_id === p.id);
    same(q.ask.text, "Put Test product in your Claude account?", "the question");
    same(s.publishing, null, "nothing happens before the yes");
    await post(`/questions/${q.id}/answer`, { option: 0 });
    const address = "https://claude.ai/code/artifact/11111111-2222-3333-4444-555555555555";
    const done = async () => {
      const now = (await get("/state")).publishing;
      if (now?.state === "failed") throw new Error(now.message);
      return now?.state === "done" && now;
    };
    same((await until("it to be published", done)).message, address, "address");
    await call("DELETE", "/publishing");
    await post(`/products/${p.key}/publish`);
    same((await until("it to be updated", done)).message, address, "the same address");
  },
  async "an artifact whose page was deleted gets a new one after a yes"() {
    const p = await product("ARTIFACT for a unit converter");
    await until("a finished artifact", async () => (await get("/state")).products.find((x) => x.key === p.key).released_commit);
    const ended = async (state) => (await get("/state")).publishing?.state === state && (await get("/state")).publishing;
    const stored = async () => (await get(`/products/${p.key}`)).product.public_url;
    const asked = async (kind) => (await get("/state")).questions.find((q) => q.kind === kind && q.product_id === p.id);
    await post(`/products/${p.key}/publish`);
    await post(`/questions/${(await asked("publish")).id}/answer`, { option: 0 });
    await until("it to be published", () => ended("done"));
    const old = await stored();
    await call("DELETE", "/publishing");
    // The stand-in takes this name to mean that the page was deleted.
    await call("PATCH", `/products/${p.key}`, { name: "GONE converter" });
    await post(`/products/${p.key}/publish`);
    await until("it to be refused", () => ended("failed"));
    const q = await asked("publish_new");
    same(q.ask.text, "The page of GONE converter in Claude can no longer be updated. Publish it as a new page?", "the question");
    same(await stored(), old, "the old address stays until the new page is there");
    await call("DELETE", "/publishing");
    await post(`/questions/${q.id}/answer`, { option: 0 });
    const done = await until("the new page", () => ended("done"));
    same(done.message, "https://claude.ai/code/artifact/66666666-7777-8888-9999-000000000000", "a new address");
    same(await stored(), done.message, "stored");
  },
  async "a yes to publishing is not lost while something else is published"() {
    const made = async (wish) => {
      const p = await product(wish);
      await until(`a finished ${wish}`, async () => (await get("/state")).products.find((x) => x.key === p.key).released_commit);
      return p;
    };
    const site = await made("WEBSITE for a florist");
    const page = await made("ARTIFACT for a packing list");
    const asked = async (p) => (await get("/state")).questions.find((q) => q.kind === "publish" && q.product_id === p.id);
    const yes = async (p) => post(`/questions/${(await asked(p)).id}/answer`, { option: 0 });
    const ended = async () => (await get("/state")).publishing?.state === "done" && (await get("/state")).publishing;
    // Keeps the website at its sign-in, whether or not an earlier scenario signed in.
    const held = async (begin, look) => {
      publisher("touch /pub/hold; rm -f /pub/signed-in");
      try {
        await begin();
        const before = await until("the sign-in", async () => (await get("/state")).publishing?.state === "sign_in" && (await get("/state")).publishing);
        await look();
        same((await get("/state")).publishing, before, "what is shown about the website");
      } finally {
        publisher("rm -f /pub/hold");
      }
      await until("the website to be published", ended);
    };
    await post(`/products/${site.key}/publish`);
    await post(`/products/${page.key}/publish`);
    await held(
      () => yes(site),
      async () => {
        same((await yes(page).catch((e) => e)).code, "busy", "a yes during another publishing");
        if (!(await asked(page))) throw new Error("the question is gone");
      },
    );
    await yes(page);
    await until("the artifact to be published", ended);
    await held(
      () => post(`/products/${site.key}/publish`),
      async () => same((await post(`/products/${page.key}/publish`).catch((e) => e)).code, "busy", "Publish it again"),
    );
  },
  async "one product uses another"() {
    const first = await ready();
    const [used, using] = ["small-nashor", "small-rift"];
    const g = (slug) => `docker exec ${name}-engine git -C /products/${slug}`;
    const write = (slug, file, text) => command(`docker exec -i ${name}-engine sh -c "mkdir -p $(dirname /products/${slug}/${file}) && cat > /products/${slug}/${file}"`, { input: text });
    const commit = (slug) => sh(`${g(slug)} add -A`) + sh(`${g(slug)} -c user.name=t -c user.email=t@t commit -qm change`);
    // Two products made from the finished one, each with an address of its own in the server.
    const server = `${sh(`docker exec ${name}-engine git -C /data/repos/${first.slug}.git show main:server.js`)}\n`;
    const more = (route) => server.replace('  if (path === "/api/health")', `${route}\n  if (path === "/api/health")`);
    const manifest = JSON.parse(sh(`docker exec ${name}-engine git -C /data/repos/${first.slug}.git show main:mandalia.json`));
    for (const slug of [used, using]) sh(`docker exec ${name}-engine git clone -q /data/repos/${first.slug}.git /products/${slug}`);
    // The second piece of the stream comes long after the test has stopped listening.
    write(used, "server.js", more(`  if (path === "/api/moves") {
    res.setHeader("content-type", "text/event-stream");
    res.write("data: one\\n\\n");
    return setTimeout(() => res.end("data: two\\n\\n"), 60_000);
  }`));
    write(used, "docs/api.md", "# API\n\n`GET /api/moves` streams the moves.\n");
    write(using, "server.js", more(`  if (path === "/api/ask") {
    const answer = fetch(\`\${process.env.SMALL_NASHOR_URL}/api/health\`);
    return answer.then(async (a) => res.end(\`\${a.status} \${await a.text()}\`));
  }`));
    const naming = (uses) => laidOut({ ...manifest, uses: [uses] });
    write(using, "mandalia.json", naming("nobody"));
    commit(used);
    commit(using);
    await post("/products/adopt", { folder: used, key: "SNS", name: "Small Nashor" });
    const refused = await post("/products/adopt", { folder: using, key: "SRF", name: "Small Rift" }).catch((e) => e);
    same(refused.code, "bad_uses", "an unknown product");
    write(using, "mandalia.json", naming(used));
    commit(using);
    await post("/products/adopt", { folder: using, key: "SRF", name: "Small Rift" });

    const land = async (product) => (await settled((await post("/tickets", { product, title: "Land", body: "Plain", status: "todo", priority: "highest" })).key)).ticket.key;
    const theirs = await land("SNS");
    const ours = await land("SRF");
    const waits = await post("/tickets", { product: "SRF", title: "Waits", status: "backlog", depends_on: [theirs] });
    same(waits.waits_for, [], "a finished one is not waited for");
    const open = (await post("/tickets", { product: "SNS", title: "Open", status: "backlog" })).key;
    await post(`/tickets/${waits.key}/links`, { kind: "depends_on", to: open });
    same((await ticket(waits.key)).ticket.waits_for, [open], "the key of the other product");

    const at = async (slug, path) => (await asPerson(slug, path)).text;
    const running = async (key) => (await get("/state")).products.find((x) => x.key === key).run_state === "running";
    await until("both to run", async () => (await running("SNS")) && running("SRF"));
    same(await at(using, "/api/ask"), "200 ok", "asked through the variable");

    const inside = (slug, script) => command(`docker exec -i ${name}-app-${slug} node -`, { input: script, timeout: 30_000 }).trim();
    const piece = inside(using, `fetch(process.env.SMALL_NASHOR_URL + "/api/moves", { signal: AbortSignal.timeout(10000) }).then(async (r) => { const { value } = await r.body.getReader().read(); console.log(new TextDecoder().decode(value)); process.exit(0); });`);
    same(piece, "data: one", "the first piece of a stream, before the second is sent");
    const get_in = (url, host) => `require("node:http").get(${JSON.stringify(url)}, { headers: { host: ${JSON.stringify(host)} }, timeout: 5000 }, (r) => { console.log(r.statusCode); process.exit(0); }).on("error", () => { console.log("none"); process.exit(0); });`;
    same(inside(used, get_in("http://engine:7700/", `${using}.localhost`)), "403", "the used one by the person's way");
    same(inside(used, get_in(`http://${name}-app-${using}:3000/`, "localhost")), "none", "the used one directly");
    // Through the published port a product comes from the same address as the person's browser.
    same((await visit(using, "/api/health")).status, 401, "another product's host without a pass");
    same((await visit(using, "/api/health", { cookie: await passFor(used) })).status, 401, "with the pass of the asking one");
    const around = inside(used, get_in(`http://host.docker.internal:${port}/api/health`, `${using}.localhost:${port}`));
    if (!["401", "none"].includes(around)) throw new Error(`through the computer: ${around}`);

    sh(`docker network disconnect ${name}-app-${using} ${name}-engine && docker restart -t 1 ${name}-engine`);
    await until("the engine to answer", () => get("/state"), 30);
    await until("the address after an update", async () => (await at(using, "/api/ask")) === "200 ok", 30);

    same((await post("/products/SNS/stop")).used_by, ["Small Rift"], "who is told");
    if (!(await at(using, "/api/ask")).startsWith("503 ")) throw new Error("a stopped product still answers");
    await post("/products/SRF/stop");
    same(sh(`docker network ls -q --filter name=${name}-app-${using}`), "", "a stopped product's network");
    await post("/products/SRF/start");
    same(await at(using, "/api/ask"), "200 ok", "started with the one it uses");

    // A ticket that connects two products: main names nothing yet, and the ticket adds the name.
    const adding = "small-kayle";
    sh(`docker exec ${name}-engine git clone -q /data/repos/${first.slug}.git /products/${adding}`);
    write(adding, "server.js", sh(`${g(using)} show main:server.js`) + "\n");
    commit(adding);
    await post("/products/adopt", { folder: adding, key: "SKY", name: "Small Kayle" });
    await settled((await post("/tickets", { product: "SKY", title: "Ask Small Nashor", body: "ADDS-USE", status: "todo", priority: "highest" })).key);
    const named = JSON.parse(sh(`docker exec ${name}-engine git -C /data/repos/${adding}.git show main:mandalia.json`)).uses;
    same(named?.join(), used, "told of the other product and given its docs");
    await until("the new version to ask the one it uses", async () => (await at(adding, "/api/ask")) === "200 ok", 60);
  },
  async "a backup can be restored"() {
    const { file } = await post("/backup");
    if (!(await get("/backups")).some((b) => b.file === file)) throw new Error("not listed");
    sh(`docker exec ${name}-engine sh -c "mkdir -p /tmp/r && tar -xzf /data/backups/${file} -C /tmp/r"`);
    const url = `postgres://postgres:test@${name}-db`;
    sh(`docker exec ${name}-engine psql ${url}/mandalia -qc "create database proof"`);
    sh(`docker exec ${name}-engine pg_restore --no-owner -d ${url}/proof /tmp/r/backups/database.dump`);
    const n = sh(`docker exec ${name}-db psql -U postgres -d proof -tAc "select count(*) from tickets"`);
    if (!(Number(n) > 0)) throw new Error(`restored ${n} tickets`);
    if (sh(`docker exec ${name}-engine tar -tzf /data/backups/${file}`).includes("secrets")) throw new Error("secrets are in the backup");
  },
  // Needs an installation that Compose looks after, so it makes its own, and releases to update it from.
  async "a new version is installed, and one that does not start is put back"() {
    const fs = await import("node:fs");
    const { createHash, generateKeyPairSync, sign } = await import("node:crypto");
    const { fileURLToPath } = await import("node:url");
    const { tmpdir } = await import("node:os");
    const root = fileURLToPath(new URL("..", import.meta.url));
    const u = `${name}-upd`;
    const at = Number(port) + 100;
    const dir = fs.mkdtempSync(`${tmpdir()}/mandalia-update-`).replaceAll("\\", "/");
    const install = (file) => `${dir}/install/${file}`;
    const [first, good, broken] = ["mandalia/engine:scenario", "mandalia/engine:99.0.0-scenario", "mandalia/engine:99.0.1-scenario"];
    for (const d of ["install", "products", "releases"]) fs.mkdirSync(`${dir}/${d}`);
    const compose = `docker compose -f "${install("compose.yaml")}" --env-file "${install(".env")}"`;
    try {
      sh(`docker build -q -t ${first} -f "${root}images/engine.Dockerfile" "${root}."`, undefined, 1_200_000);
      sh(`docker tag ${first} ${good}`);
      command(`docker build -q -t ${broken} -`, { input: `FROM ${first}\nENTRYPOINT ["false"]\n` });
      const { publicKey, privateKey } = generateKeyPairSync("ed25519");
      const key = publicKey.export({ format: "der", type: "spki" }).toString("base64");
      const test = `      MANDALIA_SCRIPTED: "1"\n      MANDALIA_CLAUDE_OF: scripted\n      MANDALIA_RELEASE_KEY: "${key}"\n`;
      const yaml = fs.readFileSync(`${root}install/compose.yaml`, "utf8").replace(/^ +MANDALIA_RELEASES: .*\n/m, (line) => line + test);
      fs.writeFileSync(install("compose.yaml"), yaml);
      const env = [`NAME=${u}`, `PORT=${at}`, `PRODUCTS=${dir}/products`, "DB_PASSWORD=test", `ENGINE_IMAGE=${first}`, "STEP_IMAGE=mandalia/step", "DB_IMAGE=postgres:18.7-trixie", `RELEASES=http://${u}-releases:8000/`];
      fs.writeFileSync(install(".env"), `${env.join("\n")}\n`);
      // Compose takes a variable of the environment before the one in .env, and tests/run.sh sets NAME.
      const env_of_compose = { ...process.env };
      // Windows does not tell capitals apart in these names.
      const ours = /^(NAME|PORT|PRODUCTS|DB_PASSWORD|ENGINE_IMAGE|STEP_IMAGE|DB_IMAGE|RELEASES|MANDALIA_FOLDER)$/i;
      for (const key of Object.keys(env_of_compose)) if (ours.test(key)) delete env_of_compose[key];
      sh(`docker run --rm --label mandalia.name=${u} -v /var/run/docker.sock:/var/run/docker.sock -e MANDALIA_NAME=${u} ${first} networks`);
      sh(`${compose} up -d`, env_of_compose);
      fs.writeFileSync(`${dir}/releases/server.js`, 'require("http").createServer((q, a) => require("fs").readFile("/r" + q.url, (e, b) => { a.statusCode = e ? 404 : 200; a.end(b); })).listen(8000);');
      sh(`docker run -d --name ${u}-releases --label mandalia.name=${u} --network ${u}-core -v "${dir}/releases:/r:ro" mandalia/step node /r/server.js`);

      // Every image is here already, so only compose.yaml is downloaded.
      const offer = (version, engine) => {
        const none = "0".repeat(64);
        const release = JSON.stringify({ version, notes: "A test.", gigabytes: 0.1, engine, step: "mandalia/step", db: "postgres:18.7-trixie", engine_sha256: none, step_sha256: none, db_sha256: none, compose_sha256: createHash("sha256").update(yaml).digest("hex") });
        fs.writeFileSync(`${dir}/releases/compose.yaml`, yaml);
        fs.writeFileSync(`${dir}/releases/release.json`, release);
        fs.writeFileSync(`${dir}/releases/release.json.sig`, sign(null, Buffer.from(release), privateKey).toString("base64"));
      };
      const ask = async (method, path) => {
        const token = sh(`docker exec ${u}-engine cat /data/secrets/cli`);
        const r = await fetch(`http://127.0.0.1:${at}/api/v1${path}`, { method, headers: { authorization: `Bearer ${token}` } });
        const v = await r.json();
        if (!r.ok) throw new Error(`${path}: ${v.message}`);
        return v;
      };
      const install_newest = async () => {
        await until("the installation to answer", () => ask("GET", "/state"));
        await ask("POST", "/update");
        return until("the update to end", async () => {
          const { updating } = await ask("GET", "/state");
          return ["done", "failed"].includes(updating?.state) && updating;
        });
      };
      const chosen = () => fs.readFileSync(install(".env"), "utf8");

      offer("99.0.0", good);
      const done = await install_newest();
      same([done.state, done.message], ["done", null], "the good update");
      same(chosen(), `${env.join("\n")}\n`.replace(first, good), "what was chosen");
      same((await ask("GET", "/backups")).length, 1, "a backup first");
      await ask("DELETE", "/update");

      // A second one, which also shows that the folder is still known after the first.
      offer("99.0.1", broken);
      const back = await install_newest();
      same(back.state, "failed", "the broken update");
      if (!back.message.includes("put back")) throw new Error(back.message);
      same(chosen(), `${env.join("\n")}\n`.replace(first, good), "put back");
      same((await ask("GET", "/backups")).length, 2, "a backup first again");
    } finally {
      sh(`docker ps -aq --filter label=mandalia.name=${u}`).split(/\s+/).filter(Boolean).forEach((id) => sh(`docker rm -f ${id}`));
      for (const kind of ["network", "volume"]) sh(`docker ${kind} ls -q --filter label=mandalia.name=${u}`).split(/\s+/).filter(Boolean).forEach((id) => sh(`docker ${kind} rm ${id}`));
      for (const image of [first, good, broken]) command(`docker image rm -f ${image}`);
      fs.rmSync(dir, { recursive: true, force: true });
    }
  },
};

let bad = 0;
for (const [title, test] of Object.entries(all)) {
  if (only.length && !only.some((o) => title.includes(o))) continue;
  const t = Date.now();
  try {
    await test();
    console.log(`ok    ${title} (${((Date.now() - t) / 1000).toFixed(0)} s)`);
  } catch (e) {
    bad++;
    console.log(`FAIL  ${title}\n      ${e.message.replace(/\n/g, "\n      ")}`);
  }
}
process.exit(bad ? 1 : 0);
