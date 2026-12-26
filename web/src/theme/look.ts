import { useEffect } from "react";
import type { Settings } from "../api/types/Settings.ts";
import type { Words } from "../words/words.ts";

export type Look = Pick<Settings, "colors" | "light" | "typefaces" | "text_size" | "still">;

export const COLORS: Words<"pink-and-cream" | "gold-and-rose" | "strawberries" | "sage" | "plum" | "linen"> = {
  "pink-and-cream": "Pink and cream",
  "gold-and-rose": "Gold and rose",
  strawberries: "Strawberries and cream",
  sage: "Sage and cream",
  plum: "Plum and blush",
  linen: "Linen and ink",
};

export const LIGHT: Words<"system" | "day" | "lamplight"> = { system: "Follow my computer", day: "By day", lamplight: "By lamplight" };

export const TYPEFACES: Words<"averia" | "alegreya" | "clear" | "round" | "system"> = {
  averia: "Soft and bookish",
  alegreya: "Calligraphic",
  clear: "Clearest to read",
  round: "Round and friendly",
  system: "My computer’s own",
};

export const TEXT_SIZE: Words<"small" | "regular" | "large" | "largest"> = { small: "Small", regular: "Regular", large: "Large", largest: "Largest" };

const lamplight = matchMedia("(prefers-color-scheme: dark)");

export function lightNow(light: string): string {
  if (light !== "system") return light;
  return lamplight.matches ? "lamplight" : "day";
}

function dress(look: Look): void {
  const root = document.documentElement;
  root.dataset.colors = look.colors;
  root.dataset.light = lightNow(look.light);
  root.dataset.type = look.typefaces;
  root.dataset.size = look.text_size;
  root.dataset.still = String(look.still);
}

/** Dresses the whole page. The choice is remembered so that the next visit opens in it at once. */
export function useLook(look: Look | null): void {
  useEffect(() => {
    if (look === null) return;
    const apply = (): void => dress(look);
    apply();
    const { colors, light, typefaces, text_size, still } = look;
    localStorage.setItem("look", JSON.stringify({ colors, light, typefaces, text_size, still }));
    lamplight.addEventListener("change", apply);
    return () => lamplight.removeEventListener("change", apply);
  }, [look]);
}

/** False on the very first visit, when setup is about to open. */
export function knownHere(): boolean {
  return localStorage.getItem("look") !== null;
}

export function dressFromMemory(): void {
  const plain: Look = { colors: "pink-and-cream", light: "system", typefaces: "averia", text_size: "regular", still: false };
  try {
    dress({ ...plain, ...(JSON.parse(localStorage.getItem("look") ?? "{}") as Partial<Look>) });
  } catch {
    dress(plain);
  }
}
