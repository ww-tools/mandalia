// Says whether the one page made by one-page.mjs works as a Claude artifact, by opening it in the
// browser and noting every address it asks for. What a page loads cannot be read from its script,
// so it is not guessed: the page is opened, scrolled to its end and each visible button pressed once.
// What only shows after more steps than that, or after typing, is not seen.
//   node open-page.mjs <folder with the finished pages> <page.html>
// Exit 0: it fits. Exit 2: it does not, with one plain sentence. Anything else is a fault of ours.
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join, posix, relative, sep } from "node:path";

/** From the step image, or in mandalia's own tests from its browser app. */
function browserOf() {
  for (const [at, name] of [
    [import.meta.url, "playwright-core"],
    [new URL("../../web/package.json", import.meta.url), "@playwright/test"],
  ]) {
    try {
      return createRequire(at)(name).chromium;
    } catch (e) {
      if (e.code !== "MODULE_NOT_FOUND") throw e;
    }
  }
  throw new Error("playwright is not installed");
}

const [root, made] = process.argv.slice(2);
const files = new Set(
  readdirSync(root, { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile())
    .map((e) => relative(root, join(e.parentPath, e.name)).split(sep).join("/")),
);
const body = readFileSync(made);

// An artifact does not lie at the root of its site, so neither does the page here.
const SITE = "http://page.invalid";
const FOLDER = "/a/";
const PAGE = `${FOLDER}page.html`;
const END = Date.now() + 25_000;
const BUTTONS = 30;

const WHY = {
  api: "The page needs a server of its own (it asks for /api/), and an artifact has none.",
  talks: "The page talks to a server while it runs, and an artifact has none.",
  server: "The page reads from a server while it runs, and an artifact has none.",
  posts: "The page sends a form to a server, and an artifact has none.",
  elsewhere: (address) => `The page loads something from elsewhere (${address.slice(0, 80)}), which an artifact cannot do.`,
  split: "The page's script is split into several files that load each other. An artifact needs it in one.",
  reads: (file) => `The page reads the file ${file} while it runs, which does not fit into one page.`,
  together: "The page puts file names together while it runs, so the files cannot be put into one page.",
  missing: (name) => `A file the page needs is missing: ${name.slice(0, 120)}`,
  another: (file) => `The product has more than one page (${file}), and an artifact is only one.`,
  framed: (file) => `The page shows another page inside it (${file}), which does not fit into one page.`,
  empty: "The page opens empty when it is one page of an artifact: there is no text, picture, field or button to see.",
  drawing:
    "The page takes a drawing out of another picture file (use href), which a browser does not do inside one page. Put the drawing into the page itself.",
  closed: "The page could not be opened in a browser, so it cannot become an artifact.",
  busy: "The page keeps the browser busy from the moment it opens and never comes to rest, so it cannot become an artifact.",
};

let reason;
let opened = false;
let last = Date.now();
const note = (why) => {
  reason ??= why;
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** The file of the finished pages an address on the page's own site means, and the name it is asked by. */
function fileOf(url) {
  let path = url.pathname;
  try {
    path = decodeURIComponent(path);
  } catch {}
  const near = path.startsWith(FOLDER) ? [path.slice(FOLDER.length), path.slice(1)] : [path.slice(1)];
  return { file: near.map((f) => posix.normalize(f)).find((f) => files.has(f)), name: path.startsWith(FOLDER) ? path.slice(FOLDER.length) : path };
}

/** What a request means. Gives "page" when it asks for the page itself, the first time. */
let given = false;
function judge(request, page) {
  const url = new URL(request.url());
  if (!/^https?:$/.test(url.protocol)) return;
  const own = url.origin === SITE;
  const kind = request.resourceType();
  const { file, name } = own ? fileOf(url) : {};
  const html = file && /\.html?$/i.test(file);
  // A new window's first request has no frame yet, and asking for it throws.
  let frame = null;
  try {
    frame = request.frame();
  } catch {}
  const moves = request.isNavigationRequest();
  const top = moves && (!frame || frame.parentFrame() === null);

  if (kind === "eventsource" || kind === "websocket") return note(WHY.talks);
  if (own && /\/api(\/|$)/.test(url.pathname)) return note(WHY.api);
  if (!/^(GET|HEAD)$/.test(request.method())) return note(moves ? WHY.posts : WHY.server);
  if (top) {
    if (own && url.pathname === PAGE && frame === page.mainFrame() && !given) {
      given = true;
      return "page";
    }
    // Anything else the page goes to is a link, and a link may lead anywhere but to a second page.
    if (html && file !== "index.html") note(WHY.another(file));
    return;
  }
  const asks = kind === "fetch" || kind === "xhr";
  if (asks && !file) return note(WHY.server);
  if (!own) return note(WHY.elsewhere(request.url()));
  const to = request.headers()["sec-fetch-dest"] ?? "";
  if (kind === "script" || /worker|script|worklet/.test(to) || /\.m?js$/i.test(file ?? url.pathname)) return note(WHY.split);
  if (asks) return note(WHY.reads(file));
  if (moves) return note(html ? WHY.framed(file) : file ? WHY.together : WHY.missing(name));
  note(file ? WHY.together : WHY.missing(name));
}

/** Waits until the page has drawn and has asked for nothing for a moment. */
async function rest(page, quiet) {
  while (!reason && Date.now() < END) {
    await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 0)))));
    if (Date.now() - last >= quiet) return;
    await sleep(40);
  }
}

/** Something to see: text, a picture, a drawing, a canvas, a field or a button. */
const shows = () =>
  Boolean(document.body?.innerText.trim()) ||
  [...document.querySelectorAll("img,picture,svg,canvas,video,input,textarea,select,button,progress,meter")].some((e) => {
    const box = e.getBoundingClientRect();
    return box.width > 0 && box.height > 0 && getComputedStyle(e).visibility !== "hidden";
  });

/** A drawing taken from another file shows nothing and asks for nothing, so it is looked for. */
const drawsFromFile = () => [...document.querySelectorAll("use")].some((e) => /^[^#]/.test(e.getAttribute("href") ?? e.getAttribute("xlink:href") ?? ""));

async function look(browser) {
  const context = await browser.newContext({ serviceWorkers: "block", acceptDownloads: false, viewport: { width: 1280, height: 800 } });
  const page = await context.newPage();
  context.on("page", (other) => other !== page && other.close().catch(() => {}));
  page.on("crash", () => note(WHY.closed));
  page.on("dialog", (d) => d.dismiss().catch(() => {}));
  await context.routeWebSocket(
    () => true,
    (socket) => {
      last = Date.now();
      note(WHY.talks);
      socket.close();
    },
  );
  await context.route(
    () => true,
    async (route) => {
      last = Date.now();
      try {
        if (/^(data|blob):/.test(route.request().url())) await route.continue();
        else if (judge(route.request(), page) === "page") await route.fulfill({ status: 200, contentType: "text/html; charset=utf-8", body });
        else await route.abort();
      } catch {}
      last = Date.now();
    },
  );

  // A page that never finishes loading is still looked at.
  await page.goto(SITE + PAGE, { waitUntil: "load", timeout: 10_000 }).catch(() => {});
  if (!given) return;
  await rest(page, 300);
  const check = async () => {
    if (!reason && (await page.evaluate(drawsFromFile))) note(WHY.drawing);
  };
  if (!reason && !(await page.evaluate(shows))) note(WHY.empty);
  await check();
  opened = true;
  if (reason) return;

  // Pictures that load late: down to the end, a screen at a time.
  await page.evaluate(async () => {
    const frame = () => new Promise((r) => requestAnimationFrame(r));
    for (let i = 0; i < 40 && scrollY + innerHeight < document.documentElement.scrollHeight - 1; i++) {
      scrollBy(0, innerHeight);
      await frame();
    }
    scrollTo(0, document.documentElement.scrollHeight);
    await frame();
  });
  await rest(page, 300);
  await check();

  const buttons = [];
  for (const b of await page.$$('button, [role="button"], input[type="button"], input[type="submit"], input[type="reset"]')) {
    if (buttons.length < BUTTONS && (await b.isVisible().catch(() => false)) && (await b.isEnabled().catch(() => false))) buttons.push(b);
  }
  for (const b of buttons) {
    if (reason || Date.now() > END) return;
    // Pressed as a person would. One that is covered or gone is pressed where it is, or not at all.
    await b.click({ timeout: 800 }).catch(() => b.evaluate((e) => e.click()).catch(() => {}));
    await rest(page, 200);
    await check();
  }
}

const browser = await browserOf().launch({ args: ["--no-sandbox", "--disable-dev-shm-usage"] });
let fault;
await Promise.race([look(browser), sleep(Math.max(0, END - Date.now()))]).catch((e) => {
  fault = e;
});
await Promise.race([browser.close().catch(() => {}), sleep(3000)]);
// What was seen counts, also when the page then ran out of time.
if (!reason && fault) throw fault;
if (!reason && !opened) reason = given ? WHY.busy : WHY.closed;
if (reason) console.error(reason);
process.exit(reason ? 2 : 0);
