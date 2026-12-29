import { cleanup, render, screen } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { Settings } from "../../src/api/types/Settings.ts";
import { LookForm } from "../../src/pages/settings/LookForm.tsx";
import { serifOf, usualColors } from "../../src/pages/settings/petalSamples.ts";

/** Petal's tokens.css in small, with a theme Petal does not have. Its button is the usual one, so it leaves it out. */
const { TOKENS } = vi.hoisted(() => ({
  TOKENS: `
/* :root { --ground: #000001; } */
:root { --serif: "Usual Face", serif; }
:root[data-type="other"] { --serif: "Other Face", "Other stand-in", serif; }
:root { --btn: #111111; --ground: #222222; --line: #333333; }
@media (max-width: 700px) {
  :root { --ground: #000002; }
}
:root[data-light="lamplight"] { --ground: #444444; --line: #555555; }
[data-colors="made-up"][data-light="day"] { --ground: #aa0000; --line: #bb0000; }
[data-colors="made-up"][data-light="lamplight"] { --ground: #cc0000; --line: #dd0000; }
[data-colors="worn"] { --btn: #999999; --ground: #999999; --line: #999999; }
`,
}));

vi.mock("../../../vendor/petal/tokens.css?raw", () => ({ default: TOKENS }));
vi.mock("../../../vendor/petal/ui", async (original) => {
  const petal = await original<typeof import("../../../vendor/petal/ui")>();
  const colors = { first: "The first", "made-up": "Made up", worn: "Worn" };
  return { ...petal, lookChoices: { ...petal.lookChoices, colors } };
});

afterEach(cleanup);

function shown(name: string): string[] {
  const parts = screen.getByRole("radio", { name }).parentElement?.querySelectorAll(".swatch i") ?? [];
  return [...parts].map((part, i) => getComputedStyle(part).getPropertyValue(["--ground", "--btn", "--line"][i] as string));
}

test("a new theme gets its sample without a list", () => {
  const style = document.head.appendChild(document.createElement("style"));
  style.textContent = TOKENS;
  // The page wears another theme than the ones looked at.
  document.documentElement.dataset.colors = "worn";
  const row = ({ children }: { children: ReactNode }) => createElement("div", null, children);
  for (const [light, made, first] of [
    ["day", ["#aa0000", "#111111", "#bb0000"], ["#222222", "#111111", "#333333"]],
    ["lamplight", ["#cc0000", "#111111", "#dd0000"], ["#444444", "#111111", "#555555"]],
  ] as const) {
    render(<LookForm settings={{ colors: "worn", light } as Settings} row={row} />);
    expect(shown("Made up")).toEqual(made);
    expect(shown("The first")).toEqual(first);
    cleanup();
  }
  style.remove();
});

test("only rules for the whole page give the usual colors and fonts", () => {
  expect(usualColors(TOKENS, "day")).toEqual({ "--ground": "#222222", "--btn": "#111111", "--line": "#333333" });
  expect(serifOf(TOKENS, "other")).toBe('"Other Face", "Other stand-in", serif');
  expect(serifOf(TOKENS, "usual")).toBe('"Usual Face", serif');
});
