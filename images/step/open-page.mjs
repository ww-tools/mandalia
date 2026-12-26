// Says whether the one page made by one-page.mjs works as a Claude artifact, by opening it in the
// browser and noting every address it asks for. What a page loads cannot be read from its script,
// so it is not guessed: the page is opened, scrolled to its end and each visible button pressed once.
// What only shows after more steps than that, or after typing, is not seen, and links are not followed.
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

// An artifact does not lie at the root of its site, so neither does the page here. It is on https, as
// on Claude's site: only there does a browser give a page crypto.randomUUID, crypto.subtle or the
// clipboard. Every request is answered here, so no certificate is needed.
const SITE = "https://page.invalid";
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

/** What a request means. Gives "page" when it asks for the page itself because it is being opened here,
 * and "stay" when the page or a new window goes somewhere: that is answered with nothing, so the page
 * stays as it is and its other buttons can still be pressed. */
let given = false;
let opening = false;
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
  if (top && opening && own && url.pathname === PAGE && frame === page.mainFrame()) {
    opening = false;
    given = true;
    return "page";
  }
  if (top) {
    if (own && /\/api(\/|$)/.test(url.pathname)) note(WHY.api);
    else if (!/^(GET|HEAD)$/.test(request.method())) note(WHY.posts);
    // Anything else the page goes to is a link, and a link may lead anywhere but to a second page.
    else if (html && file !== "index.html") note(WHY.another(file));
    return "stay";
  }
  if (own && /\/api(\/|$)/.test(url.pathname)) return note(WHY.api);
  if (!/^(GET|HEAD)$/.test(request.method())) return note(moves ? WHY.posts : WHY.server);
  const asks = kind === "fetch" || kind === "xhr";
  if (asks && !file) return note(WHY.server);
  if (!own) return note(WHY.elsewhere(request.url()));
  const to = request.headers()["sec-fetch-dest"] ?? "";
  if (kind === "script" || /worker|script|worklet/.test(to) || /\.m?js$/i.test(file ?? url.pathname)) return note(WHY.split);
  if (asks) return note(WHY.reads(file));
  if (moves) return note(html ? WHY.framed(file) : file ? WHY.together : WHY.missing(name));
  note(file ? WHY.together : WHY.missing(name));
}

/** Asks the page something. A page that is just going elsewhere cannot answer: that is no fault, it is
 * asked again, and `otherwise` stands when it still cannot. */
async function ask(page, what, otherwise) {
  for (let i = 0; i < 4 && Date.now() < END; i++) {
    try {
      return await page.evaluate(what);
    } catch (e) {
      if (!/context was destroyed|navigat|Cannot find context|frame was detached/i.test(String(e))) throw e;
      await sleep(60);
    }
  }
  return otherwise;
}

/** Waits until the page has drawn and has asked for nothing for a moment. */
async function rest(page, quiet) {
  while (!reason && Date.now() < END) {
    await ask(page, () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 0)))));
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
        else {
          const what = judge(route.request(), page);
          if (what === "page") await route.fulfill({ status: 200, contentType: "text/html; charset=utf-8", body });
          // "No content": the browser stays on the page it has, where stopping would put its error page.
          else if (what === "stay") await route.fulfill({ status: 204 });
          else await route.abort();
        }
      } catch {}
      last = Date.now();
    },
  );

  // A page that never finishes loading is still looked at.
  const open = async () => {
    opening = true;
    await page.goto(SITE + PAGE, { waitUntil: "load", timeout: 10_000 }).catch(() => {});
    const came = !opening;
    opening = false;
    if (came) await rest(page, 300);
    return came;
  };
  // The page is gone when the browser shows something else in its place (its error page, a blob:).
  const lost = () => !page.url().startsWith(`${SITE}/`);
  const check = async () => {
    if (!reason && !lost() && (await ask(page, drawsFromFile, false))) note(WHY.drawing);
  };
  if (!(await open())) return;
  // A page may begin with nothing for a moment, so an empty one is given a little longer.
  const patience = Date.now() + 4000;
  let seen = await ask(page, shows, true);
  while (!seen && !reason && Date.now() < patience) {
    await sleep(100);
    seen = await ask(page, shows, true);
  }
  if (!seen) note(WHY.empty);
  await check();
  opened = true;
  if (reason) return;

  // Pictures that load late: down to the end, a screen at a time. At once, also on a page that asks
  // for smooth scrolling, which would still be on its way when the look moves on.
  await ask(page, async () => {
    const frame = () => new Promise((r) => requestAnimationFrame(r));
    const to = (top) => scrollTo({ top, left: 0, behavior: "instant" });
    for (let i = 0; i < 40 && scrollY + innerHeight < document.documentElement.scrollHeight - 1; i++) {
      to(scrollY + innerHeight);
      await frame();
    }
    to(document.documentElement.scrollHeight);
    await frame();
  });
  await rest(page, 300);
  await check();

  const visible = async () => {
    const found = [];
    try {
      for (const b of await page.$$('button, [role="button"], input[type="button"], input[type="submit"], input[type="reset"]')) {
        if (found.length < BUTTONS && (await b.isVisible().catch(() => false)) && (await b.isEnabled().catch(() => false))) found.push(b);
      }
    } catch {}
    return found;
  };
  let buttons = await visible();
  for (let i = 0; i < buttons.length; i++) {
    if (reason || Date.now() > END) return;
    const b = buttons[i];
    // Pressed as a person would. One that is covered or gone is pressed where it is, or not at all.
    await b.click({ timeout: 800 }).catch(() => b.evaluate((e) => e.click()).catch(() => {}));
    await rest(page, 200);
    if (reason) return;
    // A button that took the page away: the page is opened again and the buttons after it are pressed there.
    if (lost()) {
      if (!(await open())) return;
      buttons = await visible();
    } else await check();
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
