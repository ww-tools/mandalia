import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import { type Browser, expect, test } from "@playwright/test";

// Loaded by its path: web/ checks its types without the template's packages.
interface Walked {
  steps: string[];
  failure: string | null;
}
type Explore = (page: unknown, walk: { url: string; seed: number; actions?: number; answer?: number; within?: number }) => Promise<Walked>;
const template = join(import.meta.dirname, "../../../template/tools/explore.ts");

/**
 * Serves one made-up page at "/". /broken answers 500, /refused 400, /file is a download. /slow.svg is a
 * picture answered after 8 s, longer than an answer may take, /soon.svg one after 3 s, /events an event stream, /poll is answered after 2 s and /slow-broken
 * answers 500 after 2.5 s.
 */
async function serve(body: string): Promise<{ url: string; server: Server; asked: string[] }> {
  const asked: string[] = [];
  const server = createServer((req, res) => {
    asked.push(req.url ?? "");
    if (req.url === "/broken") res.statusCode = 500;
    if (req.url === "/refused") res.statusCode = 400;
    if (req.url === "/file") res.setHeader("content-disposition", "attachment; filename=a.txt");
    const later = (ms: number, answer: () => void) => void setTimeout(answer, ms).unref();
    if (req.url === "/events") {
      res.writeHead(200, { "content-type": "text/event-stream" }).write("data: hello\n\n");
      return;
    }
    if (req.url === "/slow.svg" || req.url === "/soon.svg") {
      res.setHeader("content-type", "image/svg+xml");
      return later(req.url === "/slow.svg" ? 8000 : 3000, () =>
        res.end('<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80"><circle cx="40" cy="40" r="30"/></svg>'),
      );
    }
    if (req.url?.startsWith("/poll")) return later(2000, () => res.end("news"));
    if (req.url === "/slow-broken") return later(2500, () => res.writeHead(500).end());
    res.setHeader("content-type", "text/html; charset=utf-8");
    res.end(req.url === "/" ? `<!doctype html><title>x</title><body>${body}</body>` : "a file");
  });
  await new Promise<void>((done) => server.listen(0, done));
  return { url: `http://product.localhost:${(server.address() as AddressInfo).port}/`, server, asked };
}

function close(server: Server) {
  server.close();
  // Event streams and long polls would keep it open.
  server.closeAllConnections();
}

// Several walks wait for seconds on purpose.
test.describe.configure({ timeout: 120_000 });

// The limits are far above what a page needs: with 1.5 s an answer and 12 s a walk, a busy computer
// failed good pages. Only a page that hangs on purpose waits for them.
async function walk(browser: Browser, url: string, seed: number, actions = 6, answer = 5000): Promise<Walked> {
  const explore: Explore = (await import(template)).explore;
  const context = await browser.newContext({ acceptDownloads: false });
  try {
    return await explore(await context.newPage(), { url, seed, actions, answer, within: 45_000 });
  } finally {
    await context.close();
  }
}

const button = (does: string) => `<button onclick="${does}">Go</button>`;
const bad: [what: string, body: string][] = [
  ["an uncaught error: boom", button("throw new Error('boom')")],
  ["an uncaught error: nobody caught", button("Promise.reject(new Error('nobody caught'))")],
  ["an error in the console: Failed to load resource, says the product", button("console.error('Failed to load resource, says the product')")],
  ["an answer of 500 from GET /broken", button("fetch('/broken')")],
  ["an empty page", button("document.body.replaceChildren()")],
  ["the page stopped answering", button("for(;;);")],
  [
    "an uncaught error: late",
    `<h1>Wait</h1><script>setTimeout(() => document.body.insertAdjacentHTML("beforeend", \`<button onclick="throw new Error('late')">Go</button>\`), 1500)</script>`,
  ],
];

const sent = "console.error('really sent')";
const awkward = {
  "a picture that takes longer than an answer may": `<h1>Good</h1><img src="/slow.svg" alt="A circle">`,
  "Enter must not send through a skipped button": `<form onsubmit="event.preventDefault(); ${sent}">
    <label>To <input></label><button data-explore="skip">Send</button></form>`,
  "nor through one that stands outside its form": `<form id="f" onsubmit="event.preventDefault(); ${sent}"><input></form>
    <div data-explore="skip"><input type="image" form="f" alt="Send"></div>`,
  "a press must not land on a skipped part": `<div onclick="void 0" style="width: 200px">
    <button data-explore="skip" style="width: 200px" onclick="${sent}">Send</button></div>`,
  "a field that goes away while typed into": `<label>Code <input
    oninput="document.body.innerHTML = '<h1>Not the code</h1><button onclick=location.reload()>Again</button>'"></label>`,
  "a field that is switched off while typed into": `<label>Code <input oninput="this.disabled = true"></label><button>Go</button>`,
  "a page that moves on after a press": `<input><select><option>A</option></select>
    <button onclick="setTimeout(() => location.reload(), 60)">Saved</button>`,
  "options that are switched off as a group": `<select><optgroup label="x" disabled><option>A</option></optgroup>
    <option>B</option></select>`,
};

test("a walk finds each thing that must never happen", async ({ browser }) => {
  await Promise.all(
    bad.map(async ([what, body]) => {
      const { url, server } = await serve(body);
      const { failure } = await walk(browser, url, 1);
      server.close();
      expect(failure, what).toContain(what);
    }),
  );
});

test("the same seed walks the same way and says how", async ({ browser }) => {
  const { url, server } = await serve(`<label>Name <input></label><label>Age <input type="number"></label>
    <label>Colour <select><option>Red</option><option>Blue</option></select></label>
    <button onclick="this.dataset.n = 1 + Number(this.dataset.n || 0); if (this.dataset.n > 1) throw new Error('twice')">Add</button>`);
  const first = await walk(browser, url, 7, 30);
  const second = await walk(browser, url, 7, 30);
  server.close();
  expect(second.steps).toEqual(first.steps);
  expect(second.failure).toBe(first.failure);
  expect(first.failure).toContain("seed 7");
  expect(first.steps.length).toBeGreaterThan(1);
  for (const [n, step] of first.steps.entries()) expect(first.failure).toContain(`${n + 1}. ${step}`);
});

test("a walk stays in the product and leaves good pages alone", async ({ browser }) => {
  const { url, server, asked } = await serve(`<h1>Good</h1>
    <a href="https://example.com/away">Elsewhere</a>
    <a href="https://example.com/new" target="_blank">In a new window</a>
    <a href="/file" download>Download</a>
    ${button("confirm('Sure?'); prompt('Name?'); alert('Done')")}
    <button onclick="fetch('/refused', { method: 'POST' })">Refused</button>
    <button data-explore="skip" onclick="fetch('/broken')">Skipped, it would fail</button>
    <button disabled>Off</button>`);
  const { steps, failure } = await walk(browser, url, 3, 25);
  server.close();
  expect(failure).toBeNull();
  expect(steps.length).toBe(25);
  for (const used of ['link "Elsewhere"', 'link "Download"', 'button "Go"', 'button "Refused"']) expect(steps.join("\n")).toContain(used);
  expect(steps.join("\n")).not.toMatch(/Skipped|Off|left the product/);
  expect(asked).toContain("/refused");

  // Good pages that change under the walk's hands, and skipped controls that could be reached another way.
  await Promise.all(
    Object.entries(awkward).map(async ([what, body]) => {
      const page = await serve(body);
      for (const seed of [1, 2, 3]) expect((await walk(browser, page.url, seed, 8)).failure, what).toBeNull();
      page.server.close();
    }),
  );
});

test("a slow picture is not a page that stopped answering", async ({ browser }) => {
  // Seed 1 reloads within these actions.
  const besideText = async () => {
    const beside = await serve(`<h1>Good</h1><img src="/slow.svg" alt="A circle">${button("void 0")}`);
    const passed = await walk(browser, beside.url, 1, 30);
    close(beside.server);
    expect(passed.failure).toBeNull();
    expect(passed.steps).toContain("reload");
    expect(beside.asked.filter((path) => path === "/slow.svg").length).toBeGreaterThan(1);
  };

  // Nothing but the picture: it may take as long as an answer may.
  const nothingElse = async () => {
    const alone = await serve(`<a href="/"><img src="/soon.svg" alt="Again"></a>`);
    const only = await walk(browser, alone.url, 1, 3, 10_000);
    close(alone.server);
    expect(only.failure).toBeNull();
    expect(only.steps.length).toBe(3);
  };

  const hangs = async () => {
    const hanging = await serve("<h1>Loading</h1><script>for(;;);</script>");
    const stopped = await walk(browser, hanging.url, 1, 6, 1500);
    close(hanging.server);
    expect(stopped.failure).toContain("the page stopped answering");
  };
  // They mostly wait, so side by side.
  await Promise.all([besideText(), nothingElse(), hangs()]);
});

test("a request that stays open does not use up the walk", async ({ browser }) => {
  const staying = {
    "an event stream": `new EventSource("/events")`,
    "a long poll": `let n = 0; (function poll() { fetch("/poll?n=" + n++).then(poll, () => {}); })()`,
  };
  await Promise.all(
    Object.entries(staying).map(async ([what, script]) => {
      const { url, server, asked } = await serve(`<h1>Good</h1>${button("void 0")}<script>${script}</script>`);
      const { steps, failure } = await walk(browser, url, 1, 40);
      close(server);
      expect(failure, what).toBeNull();
      expect(steps.length, what).toBe(40);
      expect(
        asked.some((path) => path !== "/"),
        what,
      ).toBe(true);
    }),
  );
});

test("a slow answer of 500 is still found", async ({ browser }) => {
  // Asked as the page loads; seed 14 does not reload, which would cancel the request.
  const { url, server } = await serve(`<h1>Slow</h1>${button("void 0")}<script>fetch("/slow-broken")</script>`);
  const { steps, failure } = await walk(browser, url, 14, 40);
  close(server);
  expect(failure).toContain("an answer of 500 from GET /slow-broken");
  // The walk had stopped waiting for that address and gone on, and the answer was still heard.
  expect(steps.length).toBeGreaterThan(4);
});

test("controls that appear a moment later are used", async ({ browser }) => {
  const late = {
    "a button that appears": `<h1>Wait</h1><script>setTimeout(() => document.body.insertAdjacentHTML("beforeend", "<button>Go</button>"), 1500)</script>`,
    "a button under a layer": `<button>Go</button><div id="layer" style="position: fixed; inset: 0; background: #ccc">Wait</div>
      <script>setTimeout(() => layer.remove(), 1500)</script>`,
  };
  await Promise.all(
    Object.entries(late).map(async ([what, body]) => {
      const { url, server } = await serve(body);
      const [first, second] = await Promise.all([walk(browser, url, 1), walk(browser, url, 1)]);
      close(server);
      expect(first.failure, what).toBeNull();
      expect(first.steps.length, what).toBeGreaterThan(0);
      expect(second.steps, what).toEqual(first.steps);
    }),
  );
});

test("a walk without a step fails when the page has controls", async ({ browser }) => {
  const layer = `<div style="position: fixed; inset: 0; background: #ccc">Please wait</div>`;
  const unusable = {
    covered: `<button>Save</button>${layer}`,
    // As on a page that is another one each time a control is about to be used.
    "moved on": `<button>Save</button><script>Object.defineProperty(window, "walked", { get() {}, set() {} })</script>`,
  };
  await Promise.all(
    Object.entries(unusable).map(async ([what, body]) => {
      const { url, server } = await serve(body);
      const { steps, failure } = await walk(browser, url, 1);
      close(server);
      expect(steps, what).toEqual([]);
      expect(failure, what).toContain("no step");
      expect(failure, what).toContain('button "Save"');
    }),
  );

  const nothing = {
    "no controls": "<h1>Read me</h1>",
    "only skipped controls": `<h1>Careful</h1><button data-explore="skip">Delete</button>
      <div onclick="void 0" style="width: 200px"><button data-explore="skip" style="width: 200px">Send</button></div>`,
    "a list with nothing to choose": "<h1>Empty</h1><select><option disabled>None</option></select>",
    "a covered list with nothing to choose": `<select></select>${layer}`,
  };
  await Promise.all(
    Object.entries(nothing).map(async ([what, body]) => {
      const { url, server } = await serve(body);
      const { steps, failure } = await walk(browser, url, 1);
      close(server);
      expect(failure, what).toBeNull();
      expect(steps, what).toEqual([]);
    }),
  );

  // What was found first is what is reported.
  const broken = await serve(`<button>Save</button>${layer}<script>throw new Error("boom")</script>`);
  const { failure } = await walk(browser, broken.url, 1);
  close(broken.server);
  expect(failure).toContain("an uncaught error: boom");
});
