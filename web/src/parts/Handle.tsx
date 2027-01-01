import { Menu, type MenuItem } from "petal";
import { type MouseEvent, type PointerEvent, useEffect, useRef, useState } from "react";
import "./handle.css";

/** How long a finger rests on the handle before the row comes with it. */
const HOLD = 350;

/** What Petal's `useReorder` asks of the press that begins a drag. */
export interface Press {
  button: number;
  pointerId: number;
  clientY: number;
  currentTarget: HTMLElement;
}

const button = (box: HTMLElement | null): HTMLButtonElement | null => box?.querySelector(":scope > button") ?? null;

/**
 * The grip of a row: pressed, it opens a menu of places to go; dragged, or held by a finger and then dragged,
 * it takes the row along.
 */
export function /* petal: mandalia's own, from before Petal had Handle, MDL-134 */ Handle({
  label,
  items,
  onDrag,
}: {
  label: string;
  items: readonly MenuItem[];
  onDrag: (press: PointerEvent<HTMLElement>) => void;
}) {
  const box = useRef<HTMLSpanElement>(null);
  const press = useRef({ timer: 0, x: 0, y: 0, touch: false, dragged: false });
  const [held, setHeld] = useState(false);
  /** The menu lies in the same box: what happens there is not meant for the handle. */
  const own = (target: EventTarget): boolean => target === button(box.current);

  const letGo = (): void => {
    clearTimeout(press.current.timer);
    setHeld(false);
  };
  const down = (event: PointerEvent<HTMLElement>): void => {
    const grip = button(box.current);
    if (event.button !== 0 || !grip || !own(event.target)) return;
    const { pointerId, clientX, clientY } = event;
    const touch = event.pointerType === "touch";
    press.current = { timer: 0, x: clientX, y: clientY, touch, dragged: false };
    const drag = (): void => onDrag({ button: 0, pointerId, clientY, currentTarget: grip } as unknown as PointerEvent<HTMLElement>);
    if (!touch) {
      drag();
      return;
    }
    press.current.timer = window.setTimeout(() => {
      press.current.dragged = true;
      setHeld(true);
      drag();
    }, HOLD);
  };
  const moved = (event: PointerEvent): void => {
    const last = press.current;
    if (!own(event.target) || event.buttons === 0) return;
    if (!last.touch && Math.abs(event.clientY - last.y) >= 4) last.dragged = true;
    // A finger that moves at once is scrolling the page, not holding.
    if (last.touch && !last.dragged && Math.hypot(event.clientX - last.x, event.clientY - last.y) > 8) clearTimeout(last.timer);
  };
  // The click that ends a drag does not also open the menu. One from the keyboard always does.
  const click = (event: MouseEvent): void => {
    if (own(event.target) && event.detail !== 0 && press.current.dragged) event.preventDefault();
  };

  useEffect(() => {
    const grip = button(box.current);
    // Once held, the finger moves the row and no longer the page. It must be listening before the touch begins.
    const stay = (event: TouchEvent): void => {
      if (press.current.touch && press.current.dragged && event.cancelable) event.preventDefault();
    };
    grip?.addEventListener("touchmove", stay, { passive: false });
    return () => {
      clearTimeout(press.current.timer);
      grip?.removeEventListener("touchmove", stay);
    };
  }, []);

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: it only listens to the button inside it
    <span
      ref={box}
      className={held ? "handle held" : "handle"}
      onPointerDown={down}
      onPointerMove={moved}
      onPointerUp={letGo}
      onPointerCancel={letGo}
      onClickCapture={click}
      onContextMenu={(event) => event.preventDefault()}>
      <Menu name="" label={label} items={items} />
    </span>
  );
}
