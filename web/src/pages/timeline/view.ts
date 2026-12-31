import { type KeyboardEvent, type PointerEvent, type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";
import { DAY } from "../../words/time.ts";
import { DAY_WIDTH, type Zoom } from "./model.ts";

const KEPT = "timeline.zoom";

/** Where in the drawing today stands until the person moves it: what was done left of it, what comes right. */
const TODAY_AT = 0.55;

/** What is seen of time: from `left` on, `perDay` pixels a day, `width` pixels of it. */
export interface View {
  zoom: Zoom;
  left: number;
  perDay: number;
  width: number;
  now: number;
  narrow: boolean;
}

export const xOf = (view: View, at: number): number => ((at - view.left) / DAY) * view.perDay;

function kept(): Zoom | null {
  const value = localStorage.getItem(KEPT);
  return value === "hours" || value === "days" || value === "weeks" ? value : null;
}

/** The zoom, the place and the ways to move: wheel, drag and keys. */
export function useView(chart: RefObject<HTMLElement | null>, fitting: Zoom, now: number) {
  const [chosen, setChosen] = useState(kept);
  const [shift, setShift] = useState(0);
  const [size, setSize] = useState({ width: 800, narrow: false });
  const zoom = chosen ?? fitting;
  const perDay = DAY_WIDTH[zoom][size.narrow ? 1 : 0];
  const view: View = { zoom, perDay, now, ...size, left: now + shift - (TODAY_AT * size.width * DAY) / perDay };
  const by = (pixels: number): void => setShift((s) => s + (pixels * DAY) / perDay);
  const moved = useRef(by);
  moved.current = by;

  useLayoutEffect(() => {
    const measure = (): void => {
      const track = chart.current?.querySelector(".time-head .tl-track");
      if (track != null && track.clientWidth > 0) setSize({ width: track.clientWidth, narrow: innerWidth <= 700 });
    };
    measure();
    const watch = new ResizeObserver(measure);
    if (chart.current !== null) watch.observe(chart.current);
    return () => watch.disconnect();
  }, [chart]);

  // Over the drawing the wheel moves through time; over the names it scrolls the page as ever.
  useEffect(() => {
    const at = chart.current;
    const wheel = (event: WheelEvent): void => {
      if (event.ctrlKey || !(event.target instanceof Element) || event.target.closest(".tl-track") === null) return;
      event.preventDefault();
      const delta = Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY;
      moved.current(delta * (event.deltaMode === 1 ? 16 : 1));
    };
    at?.addEventListener("wheel", wheel, { passive: false });
    return () => at?.removeEventListener("wheel", wheel);
  }, [chart]);

  const drag = useRef<{ x: number; on: boolean } | null>(null);
  const dragged = useRef(false);
  const handlers = {
    onPointerDown(event: PointerEvent) {
      dragged.current = false;
      if (event.button === 0 && event.target instanceof Element && event.target.closest(".tl-track") !== null && event.target.closest("button, a") === null)
        drag.current = { x: event.clientX, on: false };
    },
    onPointerMove(event: PointerEvent) {
      const from = drag.current;
      if (from === null || (!from.on && Math.abs(event.clientX - from.x) < 5)) return;
      if (!from.on) event.currentTarget.setPointerCapture(event.pointerId);
      by(from.x - event.clientX);
      drag.current = { x: event.clientX, on: true };
      dragged.current = true;
    },
    onPointerUp() {
      drag.current = null;
    },
    onPointerCancel() {
      drag.current = null;
    },
    onKeyDown(event: KeyboardEvent) {
      if (event.altKey || event.ctrlKey || event.metaKey) return;
      if (event.key === "ArrowLeft" || event.key === "ArrowRight") by((event.key === "ArrowLeft" ? -0.2 : 0.2) * size.width);
      else if (event.key === "Home") setShift(0);
      else return;
      event.preventDefault();
    },
  };

  return {
    view,
    handlers,
    /** The last press moved the drawing, so it is not a press on what is there. */
    dragged,
    today: () => setShift(0),
    choose(next: Zoom) {
      localStorage.setItem(KEPT, next);
      // What is in the middle stays there, unless the person never moved: then today stays where it is.
      if (shift !== 0) setShift(shift + (0.5 - TODAY_AT) * size.width * DAY * (1 / perDay - 1 / DAY_WIDTH[next][size.narrow ? 1 : 0]));
      setChosen(next);
    },
  };
}
