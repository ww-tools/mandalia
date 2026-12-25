import type { ReactNode } from "react";
import { attempt } from "../data/cache.ts";

/** A form that sends by itself. A refusal is shown to the person. */
export function Form({ className, onSend, children }: { className: string; onSend: () => unknown; children: ReactNode }) {
  return (
    <form
      className={className}
      onSubmit={(event) => {
        event.preventDefault();
        const work = onSend();
        if (work instanceof Promise) void attempt(work);
      }}>
      {children}
    </form>
  );
}
