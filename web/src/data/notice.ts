import { Refusal, Unreachable } from "../api/client.ts";
import { createStore } from "./store.ts";

export interface Notice {
  message: string;
  fix: string;
}

export const notice = createStore<Notice | null>(null);

export function notify(error: unknown): void {
  if (error instanceof Unreachable) notice.set({ message: "That was not saved, because mandalia is not answering.", fix: "Try again when it is back." });
  else if (error instanceof Refusal) notice.set({ message: error.message, fix: error.fix });
  else notice.set({ message: "That did not work.", fix: error instanceof Error ? error.message : "" });
}

export function say(message: string): void {
  notice.set({ message, fix: "" });
}
