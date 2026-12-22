// How many entries fit in a box, so a column shows as many as fit and then "n more" (rule 2 of the heavy board).
// It never shrinks an entry to make room: it draws them all, measures the real heights, and keeps the ones that fit
// above the "n more" line. Where there is no layout (a test with no size), everything is shown.
import { useLayoutEffect, useRef, useState } from 'react';
import type { RefObject } from 'react';

/** Room kept for the "n more" button, in `rem`, so a larger text size gives fewer entries and never smaller ones. */
const MORE_REM = 3;

export function useFit(total: number, expanded: boolean): { ref: RefObject<HTMLDivElement | null>; fit: number } {
  const ref = useRef<HTMLDivElement>(null);
  // null: draw everything and measure; a number: draw that many.
  const [fit, setFit] = useState<number | null>(null);
  const size = useRef({ w: -1, h: -1 });

  // A new number of entries, or opening or closing the column, starts a fresh measurement.
  useLayoutEffect(() => {
    setFit(null);
  }, [total, expanded]);

  useLayoutEffect(() => {
    const el = ref.current;
    if (el === null || fit !== null) return;
    const height = el.clientHeight;
    if (height <= 0 || expanded) {
      setFit(Number.POSITIVE_INFINITY);
      return;
    }
    const rem = Number.parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
    const items = [...(el.querySelector('ol')?.children ?? [])];
    const heights = items.map((li) => (li instanceof HTMLElement ? li.offsetHeight : 0));
    const all = heights.reduce((a, b) => a + b, 0);
    if (all <= height) {
      setFit(Number.POSITIVE_INFINITY);
      return;
    }
    const room = height - MORE_REM * rem;
    let used = 0;
    let count = 0;
    for (const h of heights) {
      if (used + h > room) break;
      used += h;
      count += 1;
    }
    setFit(Math.max(1, count));
  }, [fit, expanded, total]);

  // When the box changes size, measure again.
  useLayoutEffect(() => {
    const el = ref.current;
    if (el === null || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => {
      const w = el.clientWidth;
      const h = el.clientHeight;
      if (w === size.current.w && h === size.current.h) return;
      size.current = { w, h };
      setFit(null);
    });
    ro.observe(el);
    return () => {
      ro.disconnect();
    };
  }, []);

  return { ref, fit: fit ?? Number.POSITIVE_INFINITY };
}
