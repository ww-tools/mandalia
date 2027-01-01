// Every screen, at every width, by day and by lamplight: nothing scrolls sideways, no word is
// cut in two and every control has a name.
import { expect, type Page, test } from "@playwright/test";
// Not the library's index: that brings its style sheets, which a test cannot load.
import { lookChoices } from "../../node_modules/petal/ui/look.js";
import { CANNOT_START } from "../../src/words/words.ts";

// Each test sets up what it needs, on the server of its worker.
test.describe.configure({ mode: "parallel" });

const WIDTHS = [390, 768, 1024, 1280, 1440];
const LIGHTS = ["day", "lamplight"];
const SETUP = { setup_done: false, terms_accepted_at: null };

interface Screen {
  path: string;
  settings?: Record<string, unknown>;
  /** Pressed first, for what only shows then. */
  press?: string;
  check?: string;
  /** No GitHub account is connected. */
  unconnected?: boolean;
}

const SCREENS: Screen[] = [
  { path: "/" },
  { path: "/", press: "Ask for a change" },
  { path: "/board" },
  { path: "/board?product=PDF&ticket=PDF-8" },
  { path: "/board?ticket=new" },
  { path: "/list" },
  { path: "/list", check: "Choose PDF-12" },
  { path: "/timeline" },
  { path: "/ticket/PDF-4" },
  { path: "/ticket/PDF-8", press: "Add a condition" },
  { path: "/ticket/PDF-8", press: "Link a ticket" },
  { path: "/ticket/PDF-10" },
  { path: "/plan/2" },
  { path: "/plan/2", press: "Change something" },
  { path: "/plan/3" },
  { path: "/reports?product=PDF" },
  { path: "/settings/look" },
  { path: "/settings/claude" },
  { path: "/settings/github" },
  { path: "/settings/github", press: "Connect GitHub", unconnected: true },
  { path: "/products/PDF" },
  { path: "/products/BOOK" },
  { path: "/products/PDF/milestones" },
  { path: "/products/PDF/areas" },
  { path: "/products/PDF/releases" },
  { path: "/products/PDF/how-it-runs" },
  { path: "/products/BOOK/how-it-runs", press: "Rename" },
  { path: "/settings/rules", press: "Add a rule" },
  { path: "/settings/backups", press: "Look for a newer version" },
  { path: "/", settings: SETUP },
  { path: "/nowhere" },
];

/** What scrolls sideways: the page, or a part of it that has a scroll bar of its own. */
function sideways(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const found: string[] = [];
    const whole = document.documentElement;
    if (whole.scrollWidth > whole.clientWidth) found.push(`the page, by ${whole.scrollWidth - whole.clientWidth} px`);
    for (const e of document.body.querySelectorAll<HTMLElement>("*")) {
      if (!["auto", "scroll"].includes(getComputedStyle(e).overflowX) || e.matches("input, textarea, select")) continue;
      if (e.scrollWidth > e.clientWidth && e.clientWidth > 0) found.push(`${e.tagName} ${e.className}, by ${e.scrollWidth - e.clientWidth} px`);
    }
    return found;
  });
}

/** Controls that a screen reader could only call "button" or "edit text". A placeholder is not a name. */
function unnamed(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const words = (node: Node): string => {
      if (!(node instanceof Element)) return node.textContent ?? "";
      if (node.getAttribute("aria-hidden") === "true") return "";
      if (node instanceof HTMLImageElement) return node.alt;
      return [...node.childNodes].map(words).join("");
    };
    const controls = "a[href], button, input:not([type=hidden]), select, textarea, summary, iframe, [role=button], [role=menuitem]";
    return [...document.querySelectorAll<HTMLElement>(controls)]
      .filter((e) => e.closest("[hidden], [aria-hidden=true]") === null)
      .filter((e) => {
        const by = (e.getAttribute("aria-labelledby") ?? "").split(" ").map((id) => document.getElementById(id)?.textContent ?? "");
        const labels = "labels" in e ? [...((e as HTMLInputElement).labels ?? [])].map(words) : [];
        const own = e.matches("a, button, summary, [role=button], [role=menuitem]") ? words(e) : "";
        return [...by, e.getAttribute("aria-label"), ...labels, own, e.title].join("").trim() === "";
      })
      .map((e) => e.outerHTML.slice(0, 120));
  });
}

/** Words that wrap in the middle, because what holds them is squeezed. */
function cut(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const found: string[] = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const node = walker.currentNode as Text;
      if (node.parentElement?.closest(".unseen, select") !== null) continue;
      for (const word of node.data.matchAll(/[\p{L}\p{N}]+/gu)) {
        const range = document.createRange();
        range.setStart(node, word.index);
        range.setEnd(node, word.index + word[0].length);
        const lines = new Set([...range.getClientRects()].filter((r) => r.width > 0).map((r) => Math.round(r.top)));
        if (lines.size > 1) found.push(word[0]);
      }
    }
    return found;
  });
}

async function open(page: Page, s: Screen, light: string): Promise<void> {
  await page.request.post("/test/reset", { data: {} });
  await page.request.post("/test/state", { data: { settings: { light, ...s.settings } } });
  if (s.unconnected === true) await page.request.post("/test/github", { data: { state: "idle" } });
  await page.goto(s.path);
  await expect(page.locator("main")).toBeVisible();
  await expect(page.locator(".skeleton")).toHaveCount(0);
  if (s.press !== undefined) await page.getByRole("button", { name: s.press, exact: true }).first().click();
  if (s.check !== undefined) await page.getByLabel(s.check).check();
  await expect(page.locator(".skeleton")).toHaveCount(0);
}

test("the checks of the screens see what is wrong", async ({ page }) => {
  await open(page, { path: "/" }, "day");
  expect(await sideways(page)).toEqual([]);
  expect(await unnamed(page)).toEqual([]);
  expect(await cut(page)).toEqual([]);
  await page.evaluate(() => {
    document
      .querySelector("main")
      ?.insertAdjacentHTML(
        "beforeend",
        '<div style="width:3000px">wide</div><input placeholder="x"><button><svg></svg></button><p style="width:2ch">narrow</p>',
      );
  });
  expect(await sideways(page)).toHaveLength(1);
  expect(await unnamed(page)).toHaveLength(2);
  expect(await cut(page)).toEqual(["narrow"]);
});

for (const width of WIDTHS)
  for (const light of LIGHTS)
    test(`no screen scrolls sideways, cuts a word or has an unnamed control, ${width} wide by ${light}`, async ({ page }) => {
      test.setTimeout(120_000);
      await page.setViewportSize({ width, height: 844 });
      for (const screen of SCREENS) {
        await open(page, screen, light);
        const at = `${screen.path} ${screen.press ?? screen.check ?? ""}`;
        expect.soft(await sideways(page), at).toEqual([]);
        expect.soft(await unnamed(page), at).toEqual([]);
        expect.soft(await cut(page), at).toEqual([]);
      }
    });

// The columns grow with the text, so the widest text is where the title is squeezed first.
test("the list leaves the title room at every width and text size", async ({ page }) => {
  test.setTimeout(120_000);
  for (const text_size of Object.keys(lookChoices.size))
    for (const width of [...WIDTHS, 701, 820, 900, 1100, 1101]) {
      await page.setViewportSize({ width, height: 844 });
      await open(page, { path: "/list", settings: { text_size } }, "day");
      // PDF-13 also waits for others: both messages in one cell.
      for (const key of ["PDF-12", "PDF-13"]) await page.request.post("/test/ticket", { data: { key, part: { cannot_start: true } } });
      await expect(page.getByText(CANNOT_START)).toHaveCount(2);
      const title = await page.locator("td.col-title").evaluateAll((all) => Math.min(...all.map((e) => e.clientWidth)));
      const at = `${width} wide, ${text_size} text`;
      expect.soft(title, at).toBeGreaterThanOrEqual(270);
      expect.soft(await sideways(page), at).toEqual([]);
      expect.soft(await cut(page), at).toEqual([]);
    }
});
