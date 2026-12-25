import { Refusal, Unreachable } from "../api/client.ts";
import { createStore } from "./store.ts";

export type Connection = { kind: "ok" } | { kind: "lost"; since: number } | { kind: "no_session" };

export const connection = createStore<Connection>({ kind: "ok" });

/** Every call reports here, so that the banner is right whichever call noticed first. */
export function noticeFailure(error: unknown): void {
  if (error instanceof Unreachable) {
    if (connection.get().kind !== "lost") connection.set({ kind: "lost", since: Date.now() });
  } else if (error instanceof Refusal && error.code === "no_session") connection.set({ kind: "no_session" });
}

export function noticeAnswer(): void {
  if (connection.get().kind !== "ok") connection.set({ kind: "ok" });
}
