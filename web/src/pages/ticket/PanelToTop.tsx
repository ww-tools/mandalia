import { useEffect, useRef, useState } from "react";
import { still } from "../../../../vendor/petal/ui/motion.ts";

/** What the button must not lie over: what can be pressed in the panel, and messages, which lie over the panel. */
const PRESSED = "a[href], button, input, select, textarea, summary, label, [role='button'], [contenteditable='true'], [data-tip]";
const GAP = 16;
const STEP = 8;

interface Place {
  left: number;
  top: number;
}

/** The free place nearest the lower right of the panel, never above its middle. `now` is kept while it is free. */
function freePlace(panel: HTMLElement, self: HTMLElement, size: number, now: Place | null): Place | null {
  const taken = [...panel.querySelectorAll(PRESSED), ...document.querySelectorAll(".toast")]
    .filter((e) => e !== self && e.checkVisibility({ visibilityProperty: true }))
    .map((e) => e.getBoundingClientRect())
    .filter((r) => r.width > 1 && r.height > 1);
  const free = ({ left, top }: Place): boolean => !taken.some((r) => left < r.right && left + size > r.left && top < r.bottom && top + size > r.top);
  const area = panel.getBoundingClientRect();
  const right = area.left + panel.clientLeft + panel.clientWidth - GAP - size;
  const low = area.bottom - GAP - size;
  const high = area.top + area.height / 2;
  const corner = { left: right, top: low };
  if (free(corner)) return corner;
  if (now && now.left >= area.left && now.left <= right && now.top >= high && now.top <= low && free(now)) return now;
  for (let left = right; left >= area.left; left -= STEP) for (let top = low; top >= high; top -= STEP) if (free({ left, top })) return { left, top };
  return null;
}

/**
 * Petal's BackToTop for the open ticket. Petal's also moves aside from what lies unseen behind the panel, and on a phone
 * the cards of the board leave it no place at all.
 */
export function PanelToTop() {
  const end = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const [place, setPlace] = useState<Place | null>(null);

  useEffect(() => {
    const room = end.current;
    const self = button.current;
    const panel = room?.parentElement;
    if (!room || !self || !panel) return;
    let frame = 0;
    const put = (): void => {
      frame = 0;
      const size = Number.parseFloat(getComputedStyle(self).width);
      const height = panel.clientHeight;
      // Room under the last row, only where the ticket is long enough for the button to come at all.
      room.toggleAttribute("data-room", panel.scrollHeight - room.offsetHeight + GAP + size > 2 * height);
      setPlace((now) => {
        const next = panel.scrollTop > height ? freePlace(panel, self, size, now) : null;
        return now?.left === next?.left && now?.top === next?.top ? now : next;
      });
    };
    const soon = (): void => {
      frame ||= requestAnimationFrame(put);
    };
    const sizes = new ResizeObserver(soon);
    sizes.observe(panel);
    const changes = new MutationObserver((all) => {
      if (all.some((change) => !room.contains(change.target))) soon();
    });
    changes.observe(document.body, { attributes: true, childList: true, subtree: true });
    // Pictures that arrive and parts that unfold move what is below them.
    const moved = ["scroll", "load", "transitionend", "animationend"] as const;
    for (const event of moved) document.addEventListener(event, soon, { capture: true, passive: true });
    return () => {
      cancelAnimationFrame(frame);
      sizes.disconnect();
      changes.disconnect();
      for (const event of moved) document.removeEventListener(event, soon, { capture: true });
    };
  }, []);

  const up = (): void => {
    const panel = end.current?.parentElement;
    if (!panel) return;
    // The keyboard first, so that the next Tab is the first thing at the top.
    panel.tabIndex = -1;
    panel.addEventListener("blur", () => panel.removeAttribute("tabindex"), { once: true });
    panel.focus({ preventScroll: true });
    panel.scrollTo({ top: 0, behavior: still() ? "instant" : "smooth" });
  };

  return (
    <div ref={end} className="to-top-room">
      <button // petal: BackToTop finds no place over the board, see above
        ref={button}
        type="button"
        className="to-top"
        style={place ?? { visibility: "hidden" }}
        aria-label="Back to top"
        onClick={up}>
        <span aria-hidden="true">↑</span>
      </button>
    </div>
  );
}
