import type { State } from "../api/shapes.ts";
import type { Settings } from "../api/types/Settings.ts";
import { attempt, put, send } from "./cache.ts";

/** Takes effect on the page at once; the engine confirms it. */
export async function saveSettings(change: Partial<Settings>): Promise<void> {
  put<State>("/state", (s) => ({ ...s, settings: { ...s.settings, ...change } }));
  await attempt(send<Settings>("PATCH", "/settings", change, ["state"]));
}
