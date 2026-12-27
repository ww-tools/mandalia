import { type ReactNode, useState } from "react";
import { attempt } from "../data/cache.ts";
import { Busy } from "./Busy.tsx";

interface Props {
  kind?: "main" | "second" | "bare";
  /** While the returned promise runs the button cannot be pressed again. A refusal is shown to the person. */
  onPress: (button: HTMLElement) => unknown;
  label?: string;
  pressed?: boolean;
  children: ReactNode;
}

export function Button({ kind = "second", onPress, label, pressed, children }: Props) {
  const [busy, setBusy] = useState(false);
  const press = async (button: HTMLElement): Promise<void> => {
    if (busy) return;
    const work = onPress(button);
    if (!(work instanceof Promise)) return;
    setBusy(true);
    await attempt(work);
    setBusy(false);
  };
  return (
    <button
      type="button"
      className={`button ${kind}`}
      aria-busy={busy}
      aria-label={label}
      aria-pressed={pressed}
      onClick={(event) => void press(event.currentTarget)}>
      {busy ? <Busy>{children}</Busy> : children}
    </button>
  );
}
