import { readFileSync } from "node:fs";
import { expect, test } from "vitest";

type Rgb = readonly [number, number, number];
type Values = Record<string, string>;

const css = readFileSync("src/theme/colors.css", "utf8");
const SETS = ["pink-and-cream", "gold-and-rose", "strawberries", "sage", "plum", "linen"];
const LIGHTS = ["day", "lamplight"];

/** The later, more particular block wins, as in the browser. */
function values(set: string, light: string): Values {
  const all: Values = {};
  for (const [, selector = "", body = ""] of css.matchAll(/([^{}]+)\{([^}]*)\}/g)) {
    const mine =
      (!selector.includes("data-light") || selector.includes(`[data-light="${light}"]`)) &&
      (!selector.includes("data-colors") || selector.includes(`"${set}"`));
    if (mine) for (const [, name = "", value = ""] of body.matchAll(/--([\w-]+):\s*([^;]+);/g)) all[name] = value;
  }
  return all;
}

/** A see-through color is what it looks like on what lies under it. */
function read(text: string, under: Rgb): Rgb {
  const hex = /^#(..)(..)(..)$/.exec(text);
  if (hex !== null) return [hex[1], hex[2], hex[3]].map((h) => Number.parseInt(h ?? "", 16)) as unknown as Rgb;
  const [r = Number.NaN, g = Number.NaN, b = Number.NaN, a = 1] = [...text.matchAll(/[\d.]+/g)].map(Number);
  return [r * a + under[0] * (1 - a), g * a + under[1] * (1 - a), b * a + under[2] * (1 - a)];
}

function luminance(color: Rgb): number {
  const [r, g, b] = color.map((c) => (c / 255 <= 0.04045 ? c / 255 / 12.92 : ((c / 255 + 0.055) / 1.055) ** 2.4)) as unknown as Rgb;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** Words, what they stand on, and what lies under that. */
const PAIRS: readonly (readonly [string, readonly string[], string])[] = [
  ["ink", ["ground", "aside", "field", "need", "tab", "tab-hover", "btn-2"], "ground"],
  ["ink", ["btn-2"], "aside"],
  ["ink", ["need-btn", "need-hover"], "need"],
  ["soft", ["ground", "aside", "field", "tab", "tab-hover"], "ground"],
  ["on-btn", ["btn", "btn-hover"], "ground"],
  ["accent-text", ["ground", "need", "tab-hover", "btn-2"], "ground"],
  ["accent-text", ["need-btn"], "need"],
  ["cold", ["ground", "aside", "tab", "tab-hover"], "ground"],
  ["leaf-text", ["ground", "tab-hover"], "ground"],
];

test.each(SETS.flatMap((set) => LIGHTS.map((light) => [set, light] as const)))("all words can be read in %s by %s", (set, light) => {
  const v = values(set, light);
  const weak: string[] = [];
  for (const [words, grounds, under] of PAIRS) {
    for (const ground of grounds) {
      const back = read(v[ground] ?? "", read(v[under] ?? "", [0, 0, 0]));
      const [a, b] = [luminance(read(v[words] ?? "", back)), luminance(back)];
      const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
      if (!(ratio >= 4.5)) weak.push(`${words} on ${ground}: ${ratio.toFixed(2)}`);
    }
  }
  expect(weak).toEqual([]);
});
