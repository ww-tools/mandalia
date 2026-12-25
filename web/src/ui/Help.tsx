import { type ReactNode, useId } from "react";
import "./ui.css";

/** Explanations stay out of the way until they are asked for. */
export function Help({ about, children }: { about: string; children: ReactNode }) {
  const id = useId();
  return (
    <>
      <button type="button" className="help" popoverTarget={id} aria-label={`About ${about}`}>
        ?
      </button>
      <span id={id} popover="auto" className="help-text">
        {children}
      </span>
    </>
  );
}
