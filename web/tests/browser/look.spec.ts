import { expect, type Page, test } from "@playwright/test";
// Not the library's index: that brings its style sheets, which a test cannot load.
import { lookChoices } from "../../node_modules/petal/ui/look.js";

/** As this browser remembers it from before mandalia used the shared library. */
const BEFORE = { colors: "plum", light: "lamplight", typefaces: "clear", text_size: "large", still: true };
const DRESSED = { "data-colors": "plum", "data-light": "lamplight", "data-type": "clear", "data-size": "large", "data-still": "true" };

test("the look chosen before is kept", async ({ page }) => {
  await page.request.post("/test/reset", { data: {} });
  await page.request.post("/test/state", { data: { settings: BEFORE } });
  await page.addInitScript((look) => localStorage.setItem("look", look), JSON.stringify(BEFORE));
  // Before mandalia has answered, the page already wears what was remembered, now in the library's words.
  await page.route("**/api/v1/state", () => {});
  await page.goto("/settings/look");
  const html = page.locator("html");
  for (const [name, value] of Object.entries(DRESSED)) await expect(html).toHaveAttribute(name, value);
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem("look") ?? "null"))).toEqual({
    colors: "plum",
    type: "clear",
    size: "large",
    still: true,
  });

  await page.unroute("**/api/v1/state");
  await page.reload();
  for (const name of [lookChoices.colors.plum, "By lamplight", lookChoices.size.large, lookChoices.type.clear, "Always still"])
    await expect(page.getByRole("radio", { name, exact: true })).toBeChecked();
  for (const [name, value] of Object.entries(DRESSED)) await expect(html).toHaveAttribute(name, value);
});

/** Settings, or the welcome page of a new installation. */
async function open(page: Page, path: "/settings/look" | "/setup", settings: object = {}) {
  await page.request.post("/test/reset", { data: {} });
  await page.request.post("/test/state", { data: { settings: { setup_done: path !== "/setup", ...settings } } });
  await page.goto(path);
  await expect(page.getByRole("group", { name: "Colors" })).toBeVisible();
}

/** Chooses it and waits for the page to wear it: a newer Petal waits for a new font first. */
async function choose(page: Page, group: string, name: string, attribute: string, value: string) {
  await page.getByRole("group", { name: group }).getByRole("radio", { name, exact: true }).check();
  await expect(page.locator("html")).toHaveAttribute(attribute, value);
}

test("both pages offer the themes of Petal by its names", async ({ page }) => {
  const rows = [
    ["Colors", lookChoices.colors],
    ["Typeface", lookChoices.type],
    ["Size of the words", lookChoices.size],
  ] as const;
  for (const path of ["/settings/look", "/setup"] as const) {
    await open(page, path);
    for (const [group, choices] of rows) {
      const radios = page.getByRole("group", { name: group }).getByRole("radio");
      await expect(radios).toHaveCount(Object.keys(choices).length);
      for (const [i, name] of Object.values(choices).entries()) await expect(radios.nth(i)).toHaveAccessibleName(name);
    }
  }
});

test("every color sample has the colors of its theme", async ({ page }) => {
  const samples = () =>
    page
      .getByRole("group", { name: "Colors" })
      .locator(".swatch")
      .evaluateAll((all) => all.map((one) => [...one.querySelectorAll("i")].map((part) => getComputedStyle(part).backgroundColor)));
  const worn = () =>
    page.evaluate(() =>
      ["--ground", "--btn", "--line"].map((name) => {
        const probe = document.body.appendChild(document.createElement("i"));
        probe.style.background = `var(${name})`;
        const color = getComputedStyle(probe).backgroundColor;
        probe.remove();
        return color;
      }),
    );
  await open(page, "/settings/look", { light: "system" });
  // The computer changes while the page is open.
  for (const [scheme, light] of [
    ["light", "day"],
    ["dark", "lamplight"],
  ] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await expect(page.locator("html")).toHaveAttribute("data-light", light);
    const seen: string[][][] = [];
    const chosen: string[][] = [];
    for (const [key, name] of Object.entries(lookChoices.colors)) {
      await choose(page, "Colors", name, "data-colors", key);
      chosen.push(await worn());
      seen.push(await samples());
    }
    for (const all of seen) expect(all, light).toEqual(chosen);
  }
});

// On a busy computer the answer to an older fetch came after the next choice and put the last one back for a moment.
test("a color chosen while an older answer is on its way stays chosen", async ({ page }) => {
  await open(page, "/settings/look");
  await page.route("**/api/v1/state", async (route) => {
    const answer = await route.fetch();
    await new Promise((done) => setTimeout(done, 400));
    await route.fulfill({ response: answer });
  });
  const [[first, firstName], [second, secondName]] = Object.entries(lookChoices.colors).slice(1, 3) as [[string, string], [string, string]];
  await choose(page, "Colors", firstName, "data-colors", first);
  const radio = page.getByRole("group", { name: "Colors" }).getByRole("radio", { name: secondName, exact: true });
  await radio.click();
  const seen = new Set<string>();
  for (let i = 0; i < 30; i++) {
    seen.add(`${await page.locator("html").getAttribute("data-colors")} ${await radio.isChecked()}`);
    await page.waitForTimeout(30);
  }
  expect([...seen]).toEqual([`${second} true`]);
  // And the engine has it.
  await page.unroute("**/api/v1/state");
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-colors", second);
});

test("every typeface is named in its own letters", async ({ page }) => {
  await open(page, "/settings/look");
  const names = page.getByRole("group", { name: "Typeface" }).locator(".face");
  const family = (element: Element) => getComputedStyle(element).fontFamily;
  const before = await names.evaluateAll((all) => all.map((one) => getComputedStyle(one).fontFamily));
  for (const [i, [key, name]] of Object.entries(lookChoices.type).entries()) {
    await choose(page, "Typeface", name, "data-type", key);
    const heading = await page.getByRole("heading", { level: 2 }).first().evaluate(family);
    expect(before[i], name).toBe(heading);
    await expect(names.nth(i)).toHaveCSS("font-family", heading);
  }
});
