import { useEffect, useState } from "react";

/** The width from which the full page has two columns (`ticket.css`). */
const TWO_COLUMNS = matchMedia("(min-width: 900px)");

/** A field of the details that is saving, or was refused: its words are only in the field itself. */
const UNSAVED = '.ticket-fields :is([aria-busy="true"], [aria-invalid="true"])';

/**
 * Whether the full page has two columns, so that its details stand beside the description. The details are
 * made anew where they move to, so the answer stays as it is while the person is in them or words are unsaved.
 */
export function useBeside(): boolean {
  const [beside, setBeside] = useState(TWO_COLUMNS.matches);
  useEffect(() => {
    let pressed = false;
    const held = () => document.activeElement?.closest(".ticket-fields") != null || document.querySelector(UNSAVED) !== null;
    // Not while the mouse is down: what is being clicked must not move away from under it.
    const settle = () => {
      if (!pressed && !held()) setBeside(TWO_COLUMNS.matches);
    };
    // Only then has the focus arrived where it goes.
    const later = () => void setTimeout(settle);
    const resized = () => {
      settle();
      // Held in the second column, which is now below everything: the person's place stays in sight.
      if (held()) document.activeElement?.closest(".ticket-fields *")?.scrollIntoView({ block: "nearest" });
    };
    const down = () => {
      pressed = true;
    };
    const up = () => {
      pressed = false;
      later();
    };
    const saving = new MutationObserver(settle);
    saving.observe(document.body, { subtree: true, attributeFilter: ["aria-busy", "aria-invalid"] });
    TWO_COLUMNS.addEventListener("change", resized);
    document.addEventListener("focusout", later);
    document.addEventListener("mousedown", down, true);
    document.addEventListener("mouseup", up, true);
    settle();
    return () => {
      saving.disconnect();
      TWO_COLUMNS.removeEventListener("change", resized);
      document.removeEventListener("focusout", later);
      document.removeEventListener("mousedown", down, true);
      document.removeEventListener("mouseup", up, true);
    };
  }, []);
  return beside;
}
