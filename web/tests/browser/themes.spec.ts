// Every theme of the Petal that mandalia is built with can be chosen, kept and shown. The themes come from
// lookChoices, so a new one is checked without a word here; what "shown" means is in theme-judge.ts.
import { readFileSync } from "node:fs";
import { expect, type Page, test } from "@playwright/test";
// Not the library's index: that brings its style sheets, which a test cannot load.
import { lookChoices } from "../../node_modules/petal/ui/look.js";
import { type ByLight, type Font, type Fonts, judgeColors, judgeSize, judgeTypeface } from "./theme-judge.ts";

// A theme of each kind after the other, with a reload for each.
test.describe.configure({ timeout: 90_000 });

/** Petal's usual theme of a kind has no rule of its own to be judged by. Petal does not give it out, so it is read
 *  from the text, as the engine does (crates/store/src/looks.rs). */
function usualOf(kind: keyof typeof lookChoices): string {
  const text = readFileSync(new URL("../../node_modules/petal/ui/look.js", import.meta.url), "utf8");
  const found = text.match(new RegExp(`const usual[^=]*=\\s*\\{[^}]*\\b${kind}:\\s*"([^"]+)"`))?.[1];
  if (found === undefined) throw new Error(`Petal's usual ${kind} could not be read from ui/look.ts`);
  return found;
}

const KINDS = {
  colors: { group: "Colors", field: "colors" },
  type: { group: "Typeface", field: "typefaces" },
  size: { group: "Size of the words", field: "text_size" },
} as const;

/** Picks each theme of a kind in Settings, starting from another, reloads, and hands the page over to be judged. */
async function each(page: Page, kind: keyof typeof KINDS, look: (key: string, name: string) => Promise<void>) {
  const { group, field } = KINDS[kind];
  const choices = Object.entries(lookChoices[kind]) as [string, string][];
  const usual = usualOf(kind);
  await page.request.post("/test/reset", { data: {} });
  for (const [key, name] of choices) {
    const other = key === usual ? choices.find(([k]) => k !== usual)?.[0] : usual;
    await page.request.post("/test/state", { data: { settings: { [field]: other } } });
    await page.goto("/settings/look");
    const radio = page.getByRole("group", { name: group }).getByRole("radio", { name, exact: true });
    const html = page.locator("html");
    await expect(html, `${name}: the page to start from`).toHaveAttribute(`data-${kind}`, String(other));
    await expect(radio, `${name}: not in Settings`).toBeVisible();
    const saved = page.waitForResponse((r) => r.request().method() === "PATCH" && r.url().endsWith("/settings"));
    await radio.check();
    await expect(html, `${name}: picking it does not change the page`).toHaveAttribute(`data-${kind}`, key);
    await saved;
    await page.reload();
    await expect(radio, `${name}: not chosen after a reload`).toBeChecked();
    await expect(html, `${name}: not worn after a reload`).toHaveAttribute(`data-${kind}`, key);
    await look(key, name);
  }
}

/** The style variables as they are with the chosen colors, and with the usual ones, by both lights. */
function colorsOf(page: Page): Promise<{ theme: ByLight; usual: ByLight }> {
  return page.evaluate(() => {
    const names = new Set<string>();
    const gather = (rules: CSSRuleList) => {
      for (const rule of rules) {
        if (rule instanceof CSSStyleRule) for (const property of rule.style) if (property.startsWith("--")) names.add(property);
        if ("cssRules" in rule) gather(rule.cssRules as CSSRuleList);
      }
    };
    for (const sheet of document.styleSheets) gather(sheet.cssRules);
    const root = document.documentElement;
    const { colors = "", light = "" } = root.dataset;
    const byLight = () => {
      const read = (by: string) => {
        root.dataset.light = by;
        const style = getComputedStyle(root);
        return Object.fromEntries([...names].map((name) => [name, style.getPropertyValue(name)]));
      };
      return { day: read("day"), lamplight: read("lamplight") };
    };
    const theme = byLight();
    delete root.dataset.colors;
    const usual = byLight();
    Object.assign(root.dataset, { colors, light });
    return { theme, usual };
  });
}

/** The fonts of the chosen typeface and of the usual one, and what became of the first font of each of the chosen. */
function fontsOf(page: Page): Promise<{ theme: Fonts; usual: Fonts; fonts: Font[] }> {
  return page.evaluate(async () => {
    const root = document.documentElement;
    const read = () => {
      const style = getComputedStyle(root);
      return { serif: style.getPropertyValue("--serif").trim(), sans: style.getPropertyValue("--sans").trim() };
    };
    const theme = read();
    const type = root.dataset.type ?? "";
    delete root.dataset.type;
    const usual = read();
    root.dataset.type = type;
    const plain = (family: string) => (family.split(",")[0] ?? "").trim().replace(/^["']|["']$/g, "");
    const fonts = [];
    for (const family of new Set([plain(theme.serif), plain(theme.sans)])) {
      const faces = [...document.fonts].filter((face) => plain(face.family) === family);
      const loaded = await Promise.all(
        faces.map((face) =>
          face.load().then(
            () => true,
            () => false,
          ),
        ),
      );
      fonts.push({ family, files: faces.length, loaded: loaded.every(Boolean) });
    }
    return { theme, usual, fonts };
  });
}

test("every color theme of Petal can be chosen, kept and shown", async ({ page }) => {
  const wrong: string[] = [];
  await each(page, "colors", async (key, name) => {
    if (key === usualOf("colors")) return;
    const { theme, usual } = await colorsOf(page);
    wrong.push(...judgeColors(name, theme, usual));
  });
  expect(wrong).toEqual([]);
});

test("every typeface of Petal can be chosen, kept and shown", async ({ page }) => {
  const wrong: string[] = [];
  await each(page, "type", async (key, name) => {
    // "System" is the computer's own fonts: it has no files, and is right without them.
    if (key === "system") return;
    const { theme, usual, fonts } = await fontsOf(page);
    // The usual typeface is its own measure: only its fonts are looked at.
    wrong.push(...judgeTypeface(name, theme, key === usualOf("type") ? { serif: "", sans: "" } : usual, fonts));
  });
  expect(wrong).toEqual([]);
});

test("every text size of Petal can be chosen, kept and shown", async ({ page }) => {
  const wrong: string[] = [];
  await each(page, "size", async (key, name) => {
    if (key === usualOf("size")) return;
    const words = page.getByRole("heading", { level: 2 }).first();
    const size = () => words.evaluate((element) => getComputedStyle(element).fontSize);
    const theme = await size();
    await page.evaluate(() => delete document.documentElement.dataset.size);
    wrong.push(...judgeSize(name, theme, await size()));
  });
  expect(wrong).toEqual([]);
});

// mandalia's pages forbid the browser to fetch from elsewhere, and then there is no request to see: without that rule
// here, what a theme would ask for shows.
test.describe(() => {
  test.use({ bypassCSP: true });

  test("the themes need nothing from the internet", async ({ page, baseURL }) => {
    const outside: string[] = [];
    let worn = "";
    await page.route(
      (url) => url.protocol.startsWith("http") && url.origin !== baseURL,
      (route) => {
        outside.push(`${worn}: asks for ${route.request().url()}`);
        return route.abort();
      },
    );
    await page.request.post("/test/reset", { data: {} });
    // A page first wears the typeface the browser remembers, the one before: its fonts would be laid to this one.
    await page.addInitScript(() => localStorage.clear());
    for (const [key, name] of Object.entries(lookChoices.type)) {
      worn = name;
      await page.request.post("/test/state", { data: { settings: { typefaces: key } } });
      // Home, not Settings: that draws the name of every typeface in its letters, so it would not be clear whose font
      // was asked for.
      await page.goto("/");
      await expect(page.locator("html")).toHaveAttribute("data-type", key);
      // A font is fetched only when words are set in it: every one of the typeface is asked for here.
      await fontsOf(page);
    }
    expect(outside).toEqual([]);
  });
});
