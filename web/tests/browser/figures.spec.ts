// The rule of the template that a changing number does not jiggle, measured with the template's own style and fonts.
import { existsSync, readFileSync } from "node:fs";
import { extname, join } from "node:path";
import { expect, test } from "@playwright/test";

const root = join(import.meta.dirname, "../../..");
const types: Record<string, string> = { ".css": "text/css", ".woff2": "font/woff2", ".woff": "font/woff" };
const places = {
  output: "<output>#</output>",
  time: "<time>#</time>",
  "table cell": "<table><tr><td><span>#</span></td></tr></table>",
  "table heading": "<table><tr><th><span>#</span></th></tr></table>",
  figures: '<span class="figures">#</span>',
  "bold figures": '<b class="figures">#</b>',
  "figures in a heading": '<h1><span class="figures">#</span></h1>',
  "small heading": '<h3 class="figures" style="width: max-content">#</h3>',
  "figures in code": '<code><span class="figures">#</span></code>',
};

test("every digit of a changing number is equally wide", async ({ page }) => {
  await page.route("http://kit.localhost/**", (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/") return route.fulfill({ contentType: "text/html", body: '<link rel="stylesheet" href="/template/src/style.css"><main></main>' });
    // What the build does: a package is looked up among the installed ones.
    const file = join(root, path.replace(/^.*\/@fontsource\//, "web/node_modules/@fontsource/"));
    if (!existsSync(file)) return route.fulfill({ status: 404 });
    return route.fulfill({ contentType: types[extname(file)] ?? "", body: readFileSync(file) });
  });
  await page.goto("http://kit.localhost/");
  const measured = await page.evaluate(async (places) => {
    const main = document.querySelector("main") as HTMLElement;
    const fonts = ["Even Sans", "Even Serif"].flatMap((name) => [400, 700].map((weight) => `${weight} 16px "${name}"`));
    const loaded = await Promise.all(fonts.map((font) => document.fonts.load(font, "0")));
    await Promise.all(["Sans", "Serif"].flatMap((kind) => [400, 700].map((w) => document.fonts.load(`${w} 16px "Averia ${kind} Libre"`))));
    const widths: Record<string, number[]> = {};
    for (const [place, html] of Object.entries(places)) {
      widths[place] = [..."0123456789"].map((digit) => {
        main.innerHTML = html.replace("#", digit.repeat(100));
        const all = main.querySelectorAll<HTMLElement>("*");
        const inner = all[all.length - 1] as HTMLElement;
        inner.style.whiteSpace = "nowrap";
        inner.style.overflowWrap = "normal";
        return Math.round(inner.getBoundingClientRect().width) / 100;
      });
    }
    return { loaded: loaded.map((faces) => faces.length), widths };
  }, places);
  expect(measured.loaded, "the fonts with even digits are there").toEqual([1, 1, 1, 1]);
  for (const [place, widths] of Object.entries(measured.widths)) {
    expect(widths[0], place).toBeGreaterThan(5);
    expect(new Set(widths).size, `${place}: ${widths.join(" ")}`).toBe(1);
  }
});
