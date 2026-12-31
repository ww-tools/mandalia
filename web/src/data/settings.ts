import type { State } from "../api/shapes.ts";
import type { Settings } from "../api/types/Settings.ts";
import { attempt, put, send } from "./cache.ts";

/** Takes effect on the page at once; the engine confirms it. */
export async function saveSettings(change: Partial<Settings>): Promise<void> {
  put<State>("/state", (s) => ({ ...s, settings: { ...s.settings, ...change } }));
  await attempt(send<Settings>("PATCH", "/settings", change, ["state"]));
}

/** The person's switch for a product's hunts. Moves at once, and back again if it is not saved. */
export async function saveHuntsItself(key: string, on: boolean): Promise<void> {
  const show = (value: boolean): void =>
    put<State>("/state", (s) => ({ ...s, products: s.products.map((p) => (p.key === key ? { ...p, hunts_itself: value } : p)) }));
  show(on);
  // With no answer the page cannot be fetched again either, so it is put back here.
  if ((await attempt(send("PATCH", `/products/${key}`, { hunts_itself: on }, ["state"]))) === null) show(!on);
}
