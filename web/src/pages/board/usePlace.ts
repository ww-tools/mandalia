import { type RefObject, useLayoutEffect } from "react";
import { useMatches } from "../../../../vendor/petal/ui/scroller.ts";

export const PHONE = "(max-width: 700px)";

/** Where each column was, for as long as the app is open. */
const kept = new Map<string, number>();

/**
 * Keeps a column where it was, over leaving the page and coming back. Wide, the column scrolls by itself; on a phone
 * the page does, and another column that was never read begins at its start.
 */
export function usePlace(inside: RefObject<HTMLElement | null>, name: string): void {
  const phone = useMatches(PHONE);
  useLayoutEffect(() => {
    const body = inside.current?.closest<HTMLElement>(".column-body");
    const board = body?.closest(".board");
    if (!body || !board) return;
    const was = kept.get(name);
    if (phone) {
      // Where the board begins to pass under the top bar.
      const bar = Number.parseFloat(document.documentElement.style.getPropertyValue("--top-bar-height")) || 0;
      const start = board.getBoundingClientRect().top + scrollY - bar;
      if (was !== undefined) scrollTo({ top: was, behavior: "instant" });
      else if (scrollY > start) scrollTo({ top: start, behavior: "instant" });
    } else body.scrollTop = was ?? 0;
    const box: HTMLElement | Window = phone ? window : body;
    const keep = (): void => void kept.set(name, phone ? scrollY : body.scrollTop);
    box.addEventListener("scroll", keep, { passive: true });
    return () => box.removeEventListener("scroll", keep);
  }, [inside, name, phone]);
}
