import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import { type Browser, expect, test } from "@playwright/test";

// Loaded by its path: web/ checks its types without the template's packages.
interface Walked {
  steps: string[];
  failure: string | null;
}
type Explore = (page: unknown, walk: { url: string; seed: number; actions?: number; answer?: number }) => Promise<Walked>;
const template = join(import.meta.dirname, "../../../template/tools/explore.ts");

/** Serves one made-up page at "/". /broken answers 500, /refused 400, /file is a download. */
async function serve(body: string): Promise<{ url: string; server: Server; asked: string[] }> {
  const asked: string[] = [];
  const server = createServer((req, res) => {
    asked.push(req.url ?? "");
    if (req.url === "/broken") res.statusCode = 500;
    if (req.url === "/refused") res.statusCode = 400;
    if (req.url === "/file") res.setHeader("content-disposition", "attachment; filename=a.txt");
    res.setHeader("content-type", "text/html; charset=utf-8");
    res.end(req.url === "/" ? `<!doctype html><title>x</title><body>${body}</body>` : "a file");
  });
  await new Promise<void>((done) => server.listen(0, done));
  return { url: `http://product.localhost:${(server.address() as AddressInfo).port}/`, server, asked };
}

async function walk(browser: Browser, url: string, seed: number, actions = 6): Promise<Walked> {
  const explore: Explore = (await import(template)).explore;
  const context = await browser.newContext({ acceptDownloads: false });
  try {
    return await explore(await context.newPage(), { url, seed, actions, answer: 1500 });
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
];

const sent = "console.error('really sent')";
const awkward = {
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
