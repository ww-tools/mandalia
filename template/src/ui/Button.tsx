import { type ReactNode, useRef, useState } from "react";
import { toast } from "./Toast";

interface Props {
  kind?: "main" | "second" | "bare";
  /** While a returned promise runs, the button does nothing. A failure is shown to the person. */
  onPress: () => unknown;
  label?: string;
  disabled?: boolean;
  children: ReactNode;
}

export function Button({ kind = "second", onPress, label, disabled, children }: Props) {
  const running = useRef(false);
  const [busy, setBusy] = useState(false);
  const press = async (): Promise<void> => {
    if (running.current) return;
    running.current = true;
    try {
      const work = onPress();
      if (work instanceof Promise) {
        setBusy(true);
        await work;
      }
    } catch (error) {
      toast(error instanceof Error ? error.message : "That did not work. Please try again.", "problem");
    } finally {
      running.current = false;
      setBusy(false);
    }
  };
  return (
    <button
      type="button"
      className={`button ${kind}`}
      aria-label={label}
      aria-busy={busy}
      disabled={disabled}
      onClick={() => void press()}
    >
      {children}
    </button>
  );
}
