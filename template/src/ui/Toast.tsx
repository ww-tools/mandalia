import { useEffect, useRef, useSyncExternalStore } from "react";
import "./ui.css";

interface Message {
  id: number;
  text: string;
  kind: "done" | "problem";
}

let messages: readonly Message[] = [];
let count = 0;
const listeners = new Set<() => void>();
const change = (next: readonly Message[]): void => {
  messages = next;
  for (const tell of listeners) tell();
};
const close = (id: number): void => change(messages.filter((m) => m.id !== id));
const listen = (tell: () => void): (() => void) => {
  listeners.add(tell);
  return () => listeners.delete(tell);
};

/** A short message in the corner. News goes away by itself; a problem stays until it is closed. */
export function toast(text: string, kind: Message["kind"] = "done"): void {
  const id = ++count;
  change([...messages, { id, text, kind }]);
  if (kind === "done") setTimeout(() => close(id), 5000);
}

/** Where the messages appear. main.tsx has it once, for the whole product. */
export function Toasts() {
  const shown = useSyncExternalStore(listen, () => messages);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    // Shown anew for each change, so that it lies over an open dialog too.
    box.current?.hidePopover();
    if (shown.length > 0) box.current?.showPopover();
  }, [shown]);
  return (
    <div ref={box} popover="manual" className="toasts" role="status">
      {shown.map((m) => (
        <div key={m.id} className="toast">
          <span className={m.kind === "problem" ? "needs" : undefined}>{m.text}</span>
          <button type="button" className="button bare" onClick={() => close(m.id)}>
            Close
          </button>
        </div>
      ))}
    </div>
  );
}
