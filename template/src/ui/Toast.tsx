import { type FocusEvent, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { flushSync } from "react-dom";
import { move } from "./motion";
import "./feedback.css";

interface Message {
  id: number;
  text: string;
  kind: "done" | "problem";
}

/** Newest first. */
let messages: readonly Message[] = [];
let count = 0;
const listeners = new Set<() => void>();
const change = (next: readonly Message[]): void => {
  messages = next;
  for (const tell of listeners) tell();
};
const close = (id: number): void => change(messages.filter((m) => m.id !== id));
const listen = (tell: () => void): (() => void) => {
  listeners.add(tell);
  return () => listeners.delete(tell);
};

/** A short message in the corner. News goes away by itself; a problem stays until it is closed. */
export function toast(text: string, kind: Message["kind"] = "done"): void {
  change([{ id: ++count, text, kind }, ...messages]);
}

/** How far each older message peeks out of the pile, and the space between them when spread out. */
const STEP = 8;

interface ItemProps {
  message: Message;
  /** Spread out: nothing goes away while the person is reading. */
  open: boolean;
  behind: number;
  bottom: number;
  height: number | undefined;
  onHeight: (id: number, height: number) => void;
  onClose: (id: number) => void;
}

function Item({ message, open, behind, bottom, height, onHeight, onClose }: ItemProps) {
  const { id, kind, text } = message;
  const box = useRef<HTMLDivElement>(null);
  const inside = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const content = inside.current;
    if (!content) return;
    // The border adds 2.
    const measure = (): void => onHeight(id, content.offsetHeight + 2);
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(content);
    return () => watch.disconnect();
  }, [id, onHeight]);
  useLayoutEffect(() => {
    const rise = [
      { opacity: 0, translate: "0 12px" },
      { opacity: 1, translate: "0 0" },
    ];
    if (box.current) void move(box.current, rise);
  }, []);
  useEffect(() => {
    if (kind !== "done" || open) return;
    const timer = setTimeout(() => close(id), 5000);
    return () => clearTimeout(timer);
  }, [id, kind, open]);
  const depth = open ? 0 : Math.min(behind, 2);
  return (
    <div
      ref={box}
      className="toast"
      data-behind={!open && behind > 0}
      data-gone={!open && behind > 2}
      style={{ bottom, height, zIndex: 1000 - behind, scale: `${1 - depth * 0.05} 1` }}
    >
      <div ref={inside} className="toast-in">
        <span className={kind === "problem" ? "needs" : undefined}>{text}</span>
        <button type="button" className="button bare" onClick={() => onClose(id)}>
          Close
        </button>
      </div>
    </div>
  );
}

/** Where the messages appear, in a pile that spreads out on pointing, focus or a tap. main.tsx has it once. */
export function Toasts() {
  const shown = useSyncExternalStore(listen, () => messages);
  const box = useRef<HTMLDivElement>(null);
  const [heights, setHeights] = useState<Record<number, number>>({});
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [tapped, setTapped] = useState(false);
  const cameFrom = useRef<HTMLElement | null>(null);
  const touched = useRef(false);
  const open = hovered || focused || tapped;
  const newest = shown[0]?.id;

  const [onHeight] = useState(
    () => (id: number, height: number) => setHeights((all) => (all[id] === height ? all : { ...all, [id]: height })),
  );

  // Open from the start, so that screen readers hear what is added.
  useLayoutEffect(() => {
    box.current?.showPopover();
    return () => box.current?.hidePopover();
  }, []);
  // A dialog opened since lies over the messages: show them anew, and only then, so that nothing flickers.
  useLayoutEffect(() => {
    if (newest === undefined || !document.querySelector("dialog:modal")) return;
    box.current?.hidePopover();
    box.current?.showPopover();
  }, [newest]);
  useEffect(() => {
    if (shown.length > 0) return;
    setHovered(false);
    setFocused(false);
    setTapped(false);
    setHeights({});
  }, [shown]);
  useEffect(() => {
    if (!tapped) return;
    const elsewhere = (event: Event): void => {
      if (!box.current?.contains(event.target as Node)) setTapped(false);
    };
    document.addEventListener("pointerdown", elsewhere);
    return () => document.removeEventListener("pointerdown", elsewhere);
  }, [tapped]);

  const closeByHand = (id: number): void => {
    const buttons = (): HTMLButtonElement[] => [...(box.current?.querySelectorAll("button") ?? [])];
    const at = buttons().indexOf(document.activeElement as HTMLButtonElement);
    flushSync(() => close(id));
    // The focused button is gone: on to the next message, or back to where the person was.
    if (at < 0) return;
    const next = buttons()[at] ?? buttons().at(-1);
    if (next) next.focus();
    else cameFrom.current?.focus();
  };
  const focus = (event: FocusEvent): void => {
    const from = event.relatedTarget as HTMLElement | null;
    if (from && !event.currentTarget.contains(from)) cameFrom.current = from;
    if (event.target.matches(":focus-visible")) setFocused(true);
  };

  const front = heights[newest ?? 0] ?? 46;
  let above = 0;
  const places = shown.map((m, i) => {
    const height = open ? (heights[m.id] ?? front) : front;
    const bottom = open ? above : Math.min(i, 2) * STEP;
    above += height + STEP;
    return { height, bottom };
  });
  const top = places.reduce((most, p) => Math.max(most, p.bottom + p.height), 0);

  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the keyboard spreads the pile by focusing a Close button.
    <div
      ref={box}
      popover="manual"
      className="toasts"
      role="status"
      aria-atomic="false"
      data-open={open}
      onPointerEnter={(e) => e.pointerType !== "touch" && setHovered(true)}
      onPointerLeave={() => setHovered(false)}
      onPointerDown={(e) => {
        touched.current = e.pointerType !== "mouse";
      }}
      onClick={(e) => {
        if (touched.current && !(e.target as Element).closest("button")) setTapped(true);
      }}
      onFocus={focus}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget)) setFocused(false);
      }}
    >
      <div className="toast-pile" style={{ height: top }}>
        {shown.map((m, i) => (
          <Item
            key={m.id}
            message={m}
            open={open}
            behind={i}
            bottom={places[i]?.bottom ?? 0}
            height={places[i]?.height}
            onHeight={onHeight}
            onClose={closeByHand}
          />
        ))}
      </div>
    </div>
  );
}
