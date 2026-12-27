import { Refusal, Unreachable } from "../api/client.ts";
import { createStore } from "./store.ts";

export interface Notice {
  message: string;
  fix: string;
}

/** As many as can be read at once. The newest is last. */
const KEPT = 3;

export const notices = createStore<readonly Notice[]>([]);

export function dismiss(notice: Notice): void {
  notices.set(notices.get().filter((n) => n !== notice));
}

function tell(message: string, fix = ""): void {
  // The same words again take the old one's place.
  const others = notices.get().filter((n) => n.message !== message || n.fix !== fix);
  notices.set([...others, { message, fix }].slice(-KEPT));
}

export function notify(error: unknown): void {
  if (error instanceof Unreachable) tell("That was not saved, because mandalia is not answering.", "Try again when it is back.");
  else if (error instanceof Refusal) tell(error.message, error.fix);
  else tell("That did not work.", error instanceof Error ? error.message : "");
}

export function say(message: string): void {
  tell(message);
}
