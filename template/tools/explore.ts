// Uses a page by itself and looks for things that must never happen. tests/explore.spec.ts runs it.
// Only types are imported, so that it can be loaded and tried on its own.
import type { ElementHandle, Page } from "@playwright/test";

export interface Walk {
  /** Where the walk starts. Its origin is the product; nothing else is visited. */
  url: string;
  /** The same seed on the same product takes the same steps. */
  seed: number;
  actions?: number;
  /** After this long no further action is started. */
  within?: number;
  /** How long the page may take to answer any one question before it counts as stopped. */
  answer?: number;
}

export interface Walked {
  steps: string[];
  /** What happened, with the seed and the steps that led there. Null when nothing did. */
  failure: string | null;
}

interface Control {
  at: number;
  name: string;
  how: "press" | "type" | "choose";
  /** The kind of box: text, number, date and so on. */
  box: string;
  options: string[];
}

// Only the browser writes these, one for every request that fails or is answered with 400 or higher.
const FROM_THE_BROWSER =
  /^(Failed to load resource|Access to .* has been blocked by CORS policy|WebSocket connection to |Fetch API cannot load|Connecting to .* violates|EventSource)/;

const TYPED: [value: string, words: string][] = [
  ["", "nothing"],
  ["a".repeat(5000), '5000 times "a"'],
  ["Zoë Ærø 日本 👩‍🚀🎉", '"Zoë Ærø 日本 👩‍🚀🎉"'],
  ["-1", '"-1"'],
];
const SPECIAL: Record<string, string[]> = {
  number: ["", "-7", "999999999999"],
  date: ["", "1900-01-01", "2999-12-31"],
  time: ["", "00:00", "23:59"],
  "datetime-local": ["", "1900-01-01T00:00", "2999-12-31T23:59"],
  month: ["", "1900-01", "2999-12"],
  week: ["", "1900-W01", "2999-W52"],
  color: ["#000000", "#ffffff"],
};

function random(seed: number): (below: number) => number {
  let a = seed >>> 0;
  return (below) => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), a | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return Math.floor((((t ^ (t >>> 14)) >>> 0) / 4294967296) * below);
  };
}

class Stopped extends Error {}

function limited<T>(work: Promise<T>, ms: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_, no) => {
    timer = setTimeout(() => no(new Stopped(`the page stopped answering for ${ms} ms`)), ms);
  });
  return Promise.race([work, late]).finally(() => clearTimeout(timer));
}

/** Where controls() keeps what it found, for the next question to the page. */
type Kept = Window & { walked?: HTMLElement[] };

const pause = (ms: number) => new Promise((done) => setTimeout(done, ms));
const moved = (e: unknown) => /context was destroyed|navigat|Cannot find context/i.test(String(e));

/** Whether there is nothing at all to see or use. Runs in the page. */
function isEmpty(): boolean {
  const seen = (e: Element) => {
    const box = e.getBoundingClientRect();
    return box.width > 0 && box.height > 0 && e.checkVisibility({ visibilityProperty: true, opacityProperty: true });
  };
  const things = "a[href],button,input,select,textarea,img,picture,svg,canvas,video,audio,iframe,object,embed";
  const look = (root: Element | ShadowRoot): boolean =>
    [...root.childNodes].some((node) => {
      if (node.nodeType === Node.TEXT_NODE) {
        if (!node.textContent?.trim()) return false;
        const range = document.createRange();
        range.selectNodeContents(node);
        const holder = node.parentElement ?? (root as ShadowRoot).host;
        return range.getClientRects().length > 0 && holder.checkVisibility({ visibilityProperty: true });
      }
      if (!(node instanceof Element) || node.matches("script,style,noscript,template")) return false;
      if (seen(node) && (node.matches(things) || getComputedStyle(node).backgroundImage.includes("url("))) return true;
      return look(node) || (node.shadowRoot !== null && look(node.shadowRoot));
    });
  return !look(document.body ?? document.documentElement);
}

/** The visible, enabled controls, in the order of the page. Runs in the page. */
function controls(): Control[] {
  const all = [
    ...document.querySelectorAll<HTMLElement>(
      'a[href],button,input,textarea,select,summary,[onclick],[contenteditable=""],[contenteditable="true"],' +
        '[tabindex]:not([tabindex="-1"]),[role=button],[role=link],[role=tab],[role=menuitem],[role=checkbox],' +
        "[role=radio],[role=switch],[role=option]",
    ),
  ].filter(
    (e) =>
      !e.closest('[data-explore="skip"],[inert],[aria-disabled="true"]') &&
      !e.matches(":disabled,input[type=hidden],input[type=file]") &&
      e.getClientRects().length > 0 &&
      e.checkVisibility({ visibilityProperty: true }),
  );
  (window as unknown as Kept).walked = all;
  const named = new Map<string, number>();
  return all.map((e, at) => {
    const input = e instanceof HTMLInputElement ? e : null;
    const typed =
      (input && !/^(button|submit|reset|checkbox|radio|image|range)$/.test(input.type) && !input.readOnly) ||
      (e instanceof HTMLTextAreaElement && !e.readOnly) ||
      e.isContentEditable;
    const how = e instanceof HTMLSelectElement ? "choose" : typed ? "type" : "press";
    const words =
      e.getAttribute("aria-label") ||
      (e as HTMLInputElement).labels?.[0]?.childNodes[0]?.textContent?.trim() ||
      (e as HTMLInputElement).labels?.[0]?.innerText ||
      (how === "press" ? e.innerText || input?.value : "") ||
      e.getAttribute("placeholder") ||
      e.getAttribute("title") ||
      e.querySelector("img")?.alt ||
      e.getAttribute("name") ||
      e.id;
    const kind = e.matches("a,[role=link]")
      ? "link"
      : how === "type"
        ? "field"
        : how === "choose"
          ? "list"
          : input && /checkbox|radio/.test(input.type)
            ? input.type
            : "button";
    let name = `${kind} "${(words ?? "").replace(/\s+/g, " ").trim().slice(0, 40)}"`;
    const before = named.get(name) ?? 0;
    named.set(name, before + 1);
    if (before) name += ` (number ${before + 1} of that name)`;
    const options = e instanceof HTMLSelectElement ? [...e.options] : [];
    return {
      at,
      name,
      how,
      box: input?.type ?? (e instanceof HTMLTextAreaElement ? "textarea" : "text"),
      options: options.map((o) => (o.matches(":disabled") ? "" : o.text.trim().slice(0, 40))),
    };
  });
}

/**
 * Scrolls to a control and gives the point where a press reaches it. Null when something lies over it
 * or a skipped part is there, "moved" when the page is not the one the control was found on.
 */
function reach(at: number): { x: number; y: number } | "moved" | null {
  const e = (window as unknown as Kept).walked?.[at];
  if (!e) return "moved";
  e.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
  const box = e.getClientRects()[0];
  if (!box) return null;
  const point = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  const hit = document.elementFromPoint(point.x, point.y);
  const labels = [...((e as HTMLInputElement).labels ?? [])];
  if (!hit || hit.closest('[data-explore="skip"]')) return null;
  return e.contains(hit) || labels.some((l) => l.contains(hit)) ? point : null;
}

/**
 * Whether Enter may be pressed in a field: it is still there, and the button that Enter would press
 * for its form, the form's first one that sends, is not skipped. Runs in the page.
 */
function mayEnter(field: Element): boolean {
  const form = (field as HTMLInputElement).form;
  const sends = [...document.querySelectorAll<HTMLButtonElement | HTMLInputElement>("button,input")].find(
    (b) => form && b.form === form && (b.type === "submit" || b.type === "image"),
  );
  return field.isConnected && !sends?.closest('[data-explore="skip"]');
}

/** Walks one page of its own context from `url`. It stops at the first thing that must never happen. */
export async function explore(page: Page, walk: Walk): Promise<Walked> {
  const { url, seed, actions = 40, within = 12_000, answer = 4000 } = walk;
  const origin = new URL(url).origin;
  const context = page.context();
  const next = random(seed);
  const steps: string[] = [];
  const open = new Set<unknown>();
  let problem: string | null = null;
  const found = (what: string) => {
    problem ??= what.slice(0, 600);
  };

  page.on("pageerror", (e) => found(`an uncaught error: ${e.message}`));
  page.on("console", (m) => {
    if (m.type() !== "error") return;
    // What the product writes has arguments; what the browser writes by itself has none.
    if (m.args().length === 0 && FROM_THE_BROWSER.test(m.text())) return;
    found(`an error in the console: ${m.text()}`);
  });
  page.on("crash", () => found("the page crashed"));
  page.on("dialog", (d) => void d.accept(d.type() === "prompt" ? "Zoë" : undefined).catch(() => {}));
  context.on("page", (other) => {
    if (other !== page) void other.close().catch(() => {});
  });
  context.on("response", (r) => {
    if (r.status() >= 500 && new URL(r.url()).origin === origin) {
      found(`an answer of ${r.status()} from ${r.request().method()} ${new URL(r.url()).pathname}`);
    }
  });
  page.on("request", (r) => {
    if (r.url().startsWith(origin)) open.add(r);
  });
  page.on("requestfinished", (r) => open.delete(r));
  page.on("requestfailed", (r) => open.delete(r));
  // Another address is never opened: "no content" leaves the page where it is.
  await context.route(
    (to) => to.origin !== origin,
    (route) => (route.request().isNavigationRequest() ? route.fulfill({ status: 204 }) : route.fallback()),
  );

  /** A question to the page, asked again when the page moved on meanwhile. */
  async function ask<T>(question: () => Promise<T>): Promise<T> {
    const until = Date.now() + answer;
    for (;;) {
      try {
        return await limited(question(), Math.max(1, until - Date.now()));
      } catch (e) {
        if (e instanceof Stopped) throw new Stopped(`the page stopped answering for ${answer} ms`);
        if (!moved(e) || Date.now() >= until) throw e;
        await pause(50);
      }
    }
  }

  /**
   * Uses a control that was found a moment ago. When it has gone or been switched off meanwhile, the
   * action is simply over: whether the page still answers and shows something is for look() to say.
   */
  async function attempt(use: () => Promise<unknown>): Promise<void> {
    try {
      await limited(use(), answer);
    } catch (e) {
      if (e instanceof Stopped) throw e;
    }
  }
  // Shorter than `answer`, so that a control that cannot be used is not taken for a page that stopped.
  const patience = { timeout: Math.min(1000, answer / 3) };

  async function look(): Promise<void> {
    // Until the product's own requests are answered; one that stays open is not waited for long.
    const until = Date.now() + 1500;
    do await pause(50);
    while (open.size > 0 && Date.now() < until);
    await ask(() => page.evaluate(() => new Promise((done) => setTimeout(done, 0))));
    if (!page.url().startsWith(`${origin}/`)) {
      steps.push("(the page left the product; opened the start again)");
      await ask(() => page.goto(url));
    }
    // A page that is loading or fading in gets a moment.
    const shown = Date.now() + 2000;
    while (!problem && (await ask(() => page.evaluate(isEmpty)))) {
      if (Date.now() >= shown) found("an empty page");
      await pause(100);
    }
  }

  /** One action. False when the page has no control to use. */
  async function act(): Promise<boolean> {
    const choices = await ask(() => page.evaluate(controls));
    if (choices.length === 0) return false;
    const other = next(100);
    if (
      other < 8 &&
      (await ask(() =>
        page.evaluate(() => (window as unknown as { navigation: { canGoBack: boolean } }).navigation.canGoBack),
      ))
    ) {
      steps.push("go back");
      await attempt(() => page.evaluate(() => history.back()));
      return true;
    }
    if (other >= 95) {
      steps.push("reload");
      await attempt(() => page.reload());
      return true;
    }
    while (choices.length > 0) {
      const [control] = choices.splice(next(choices.length), 1) as [Control];
      const point = await ask(() => page.evaluate(reach, control.at));
      if (point === "moved") return true;
      if (!point) continue;
      const element = async () => {
        const kept = await ask(() => page.evaluateHandle((at) => (window as unknown as Kept).walked?.[at], control.at));
        return kept.asElement() as ElementHandle<HTMLElement> | null;
      };
      if (control.how === "choose") {
        const usable = control.options.flatMap((text, index) => (text ? [{ text, index }] : []));
        const option = usable[next(usable.length)];
        if (!option) continue;
        steps.push(`choose "${option.text}" in ${control.name}`);
        const list = await element();
        if (list) await attempt(() => list.selectOption({ index: option.index }, patience));
      } else if (control.how === "type") {
        const special = SPECIAL[control.box];
        let [value, words] = TYPED[next(TYPED.length)] as [string, string];
        if (special) {
          value = special[next(special.length)] as string;
          words = value ? `"${value}"` : "nothing";
        }
        const enter = control.box !== "textarea" && next(3) === 0;
        steps.push(`type ${words} into ${control.name}`);
        const field = await element();
        if (field) {
          await attempt(async () => {
            await field.fill(value, patience);
            if (!enter || !(await field.evaluate(mayEnter))) return;
            steps[steps.length - 1] += ", then press Enter";
            await field.press("Enter", patience);
          });
        }
      } else {
        steps.push(`press ${control.name}`);
        await ask(() => page.mouse.click(point.x, point.y));
      }
      return true;
    }
    return false;
  }

  try {
    const deadline = Date.now() + within;
    await ask(() => page.goto(url));
    await look();
    for (let n = 0; n < actions && !problem && Date.now() < deadline; n++) {
      if (!(await act())) break;
      await look();
    }
    // What the last action set going may still fail.
    if (!problem) await pause(300);
  } catch (e) {
    found(e instanceof Stopped ? e.message : `the page could not be used: ${String(e)}`);
  }

  const list = steps.map((step, n) => `${n + 1}. ${step}`).join("\n");
  const failure = problem
    ? `The walk with seed ${seed} found ${problem}\nSteps, from ${new URL(url).pathname} with no saved data:\n${list || "(only opening the page)"}`
    : null;
  return { steps, failure };
}
