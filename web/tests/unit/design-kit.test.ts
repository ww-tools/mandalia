// @vitest-environment node
// The template carries its own copy of the design variables and fonts. They must not drift from the app's.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { expect, test } from "vitest";

const read = (path: string) => readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");
const app = read("web/src/theme/colors.css") + read("web/src/theme/base.css");
const kit = read("template/design/tokens.css");

type Screen = { colors?: string | undefined; light?: string; dark: boolean; narrow: boolean };

function matches(media: string, screen: Screen): boolean {
  if (media === "") return true;
  if (media === "(prefers-color-scheme: dark)") return screen.dark;
  if (media === "not all and (prefers-color-scheme: dark)") return !screen.dark;
  return media === "(max-width: 700px)" && screen.narrow;
}

// The variables that end up on <html>. Only selectors made of :root and [data-...] can set them.
function resolve(css: string, screen: Screen): Record<string, string> {
  const found: { weight: number; body: string }[] = [];
  const rules = /(?:@media ([^{]+)\{\s*)?([^{}@]+)\{([^{}]*)\}/g;
  for (const [, media = "", selectors = "", body = ""] of css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(rules)) {
    if (!matches(media.trim(), screen)) continue;
    const weights = selectors.split(",").map((selector) => {
      const parts = selector
        .replace("}", "")
        .trim()
        .match(/^(?::root|\[data-[a-z]+="[a-z-]+"\])+$/);
      if (!parts) return 0;
      const attributes = [...parts[0].matchAll(/\[data-([a-z]+)="([a-z-]+)"\]/g)];
      const all = attributes.every(([, name, value]) => screen[name as "colors" | "light"] === value);
      return all ? attributes.length + (parts[0].includes(":root") ? 1 : 0) : 0;
    });
    const weight = Math.max(...weights);
    if (weight > 0) found.push({ weight, body });
  }
  const values: Record<string, string> = {};
  for (const { body } of found.sort((a, b) => a.weight - b.weight)) {
    for (const [, name = "", value = ""] of body.matchAll(/(--[\w-]+|color-scheme):\s*([^;]+);/g)) values[name] = value;
  }
  return values;
}

const sets = [...new Set([...app.matchAll(/\[data-colors="([a-z-]+)"\]/g)].map(([, name = ""]) => name))];

test("the template's variables resolve as the app's do, in every set and both lights", () => {
  expect(sets).toContain("pink-and-cream");
  for (const colors of [undefined, ...sets]) {
    for (const light of ["day", "lamplight"]) {
      for (const narrow of [false, true]) {
        const dark = light === "lamplight";
        const wanted = resolve(app, { colors: colors ?? "pink-and-cream", light, dark, narrow });
        const got = resolve(kit, { colors, light, dark, narrow });
        expect(got, `${colors ?? "default"}, ${light}, narrow: ${narrow}`).toEqual(wanted);
      }
    }
  }
});

test("the template pins the same fonts as the app", () => {
  const ours = JSON.parse(read("web/package.json")).dependencies;
  const theirs = JSON.parse(read("template/package.json")).dependencies;
  const locked = JSON.parse(read("template/package-lock.json")).packages;
  for (const font of ["averia-serif-libre", "averia-sans-libre", "courier-prime"]) {
    const name = `@fontsource/${font}`;
    expect(theirs[name], name).toBe(ours[name]);
    expect(locked[`node_modules/${name}`]?.version, name).toBe(ours[name]);
  }
});

test("the app's digit fonts are the same as the template's", () => {
  for (const file of ["even-sans-400.woff2", "even-sans-700.woff2"]) {
    const bytes = (folder: string) => readFileSync(new URL(`../../../${folder}/${file}`, import.meta.url));
    expect(bytes("web/src/fonts").equals(bytes("template/src/fonts")), file).toBe(true);
  }
});

test("the untouched template passes its own design check", () => {
  const cwd = new URL("../../../template/", import.meta.url);
  expect(execFileSync(process.execPath, ["design/check.mjs"], { cwd, encoding: "utf8" })).toBe("");
});
