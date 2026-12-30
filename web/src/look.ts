// How the pages look: what the person chose in mandalia, put on the page by Petal. Petal's look has no choice of
// day or lamplight, so that one is kept and applied here.
import { useEffect } from "react";
import { applyLook, type Look, setLook, shine } from "../../vendor/petal/ui";
import type { Settings } from "./api/types/Settings.ts";

export type Chosen = Pick<Settings, "colors" | "light" | "typefaces" | "text_size" | "still">;

const computer = (): MediaQueryList => matchMedia("(prefers-color-scheme: dark)");

export function lightNow(light: string): "day" | "lamplight" {
  if (light === "day" || light === "lamplight") return light;
  return computer().matches ? "lamplight" : "day";
}

/** The bar above the page on a phone's home screen takes the page's own ground. */
function colorPhoneBar(): void {
  const ground = getComputedStyle(document.documentElement).getPropertyValue("--ground").trim();
  document.querySelector('meta[name="theme-color"]')?.setAttribute("content", ground);
}

/** Dresses the whole page. The choice is remembered so that the next visit opens in it at once. */
export function useChosenLook(chosen: Chosen | null): void {
  // Petal puts a choice on the page a moment later, inside its wipe: the bar follows what the page then wears.
  useEffect(() => {
    colorPhoneBar();
    const worn = new MutationObserver(colorPhoneBar);
    worn.observe(document.documentElement, { attributes: true });
    return () => worn.disconnect();
  }, []);
  useEffect(() => {
    if (chosen === null) return;
    const { colors, light, typefaces, text_size, still } = chosen;
    setLook({ colors: colors as Look["colors"], type: typefaces as Look["type"], size: text_size as Look["size"], still });
    localStorage.setItem("light", light);
    const follow = (): void => shine(lightNow(light));
    follow();
    const changes = computer();
    changes.addEventListener("change", follow);
    return () => changes.removeEventListener("change", follow);
  }, [chosen]);
}

/** False on the very first visit, when setup is about to open. */
export function knownHere(): boolean {
  return localStorage.getItem("look") !== null;
}

/** Before mandalia used Petal, the look was remembered under its own names, the light with it. */
function rewriteOld(): void {
  try {
    const old = JSON.parse(localStorage.getItem("look") ?? "null") as Partial<Chosen> | null;
    if (old?.typefaces === undefined && old?.text_size === undefined) return;
    const { colors, light, typefaces, text_size, still } = old;
    localStorage.setItem("look", JSON.stringify({ colors, type: typefaces, size: text_size, still }));
    if (light !== undefined) localStorage.setItem("light", light);
  } catch {
    // Nothing that can be read: the usual look.
  }
}

/** Before the first paint, from what this browser remembers. */
export function dressFromMemory(): void {
  rewriteOld();
  applyLook();
  document.documentElement.dataset.light = lightNow(localStorage.getItem("light") ?? "system");
}
