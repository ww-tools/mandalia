import { type RefObject, useEffect, useLayoutEffect, useState } from "react";

/**
 * How many open tickets of a milestone to show, so that all rows are in sight without scrolling. It is measured, as
 * names wrap and typefaces differ: begun with as many as the window could hold and lowered, before it is seen, until
 * the end of the list is inside. `of` names what is drawn; `held` once the person has opened or closed
 * something, which then stays as it was.
 */
export function useRoom(list: RefObject<HTMLElement | null>, of: string, held: boolean): number {
  const most = Math.max(2, Math.floor(innerHeight / 45));
  const [fonts, setFonts] = useState(false);
  useEffect(() => void document.fonts?.ready.then(() => setFonts(true)), []);
  const drawn = `${innerWidth} ${innerHeight} ${fonts} ${of}`;
  const [fit, setFit] = useState({ of: "", room: most });
  const room = held || fit.of === drawn ? fit.room : most;
  useLayoutEffect(() => {
    if (held || list.current === null) return;
    // The status line lies over the foot of a wide window.
    const foot = document.querySelector("footer")?.getBoundingClientRect().top ?? 0;
    const over = list.current.getBoundingClientRect().bottom + scrollY - (foot > 0 && foot < innerHeight ? foot : innerHeight);
    const next = over > 0 ? Math.max(2, room - Math.max(1, Math.floor(over / 70))) : room;
    if (next !== fit.room || fit.of !== drawn) setFit({ of: drawn, room: next });
  });
  return room;
}

/**
 * Whether the page is long enough for Petal's "Back to top" to come, which it does above two windows. Only then does
 * the chart leave it a strip (`to-top-strip`): at the first view every pixel of the width is needed. The strip makes
 * names wrap and so the page a little longer, hence the gap between on and off, or it would switch back and forth.
 */
export function useLong(chart: RefObject<HTMLElement | null>): boolean {
  const [long, setLong] = useState(false);
  useEffect(() => {
    if (chart.current === null) return;
    const measure = (): void => {
      const windows = document.documentElement.scrollHeight / innerHeight;
      setLong((was) => (was ? windows > 1.7 : windows > 1.9));
    };
    const sizes = new ResizeObserver(measure);
    sizes.observe(chart.current);
    addEventListener("resize", measure);
    return () => {
      sizes.disconnect();
      removeEventListener("resize", measure);
    };
  }, [chart]);
  return long;
}
