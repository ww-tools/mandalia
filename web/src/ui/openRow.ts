import type { MouseEvent } from "react";
import { go } from "../data/url.ts";

/** Makes a whole row lead somewhere, except where it holds something else to press. */
export function openRow(to: string): (event: MouseEvent<HTMLElement>) => void {
  return (event) => {
    if (event.target instanceof Element && event.target.closest("a, button, input, select, label, form, [popover]") === null) go(to);
  };
}
