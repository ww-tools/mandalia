import { cloneElement, type ReactElement, useId, useRef } from "react";
import { place } from "./place";
import "./ui.css";

/** A few words about a control, shown while it is pointed at or has the focus. The child is that control. */
export function Tooltip({ text, children }: { text: string; children: ReactElement<{ "aria-describedby"?: string }> }) {
  const id = useId();
  const around = useRef<HTMLSpanElement>(null);
  const tip = useRef<HTMLSpanElement>(null);
  const leaving = useRef<number>(undefined);

  const show = (): void => {
    clearTimeout(leaving.current);
    const control = around.current?.firstElementChild;
    if (!control || !tip.current) return;
    tip.current.showPopover();
    place(control, tip.current);
  };
  const hide = (): void => tip.current?.hidePopover();
  // A moment's grace, so that the pointer can travel onto the words.
  const leave = (): void => {
    leaving.current = window.setTimeout(hide, 100);
  };

  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: it only listens to the control inside it
    <span
      ref={around}
      onPointerEnter={show}
      onPointerLeave={leave}
      onFocus={show}
      onBlur={hide}
      onKeyDown={(e) => e.key === "Escape" && hide()}
    >
      {cloneElement(children, { "aria-describedby": id })}
      <span ref={tip} id={id} role="tooltip" popover="manual" className="tooltip">
        {text}
      </span>
    </span>
  );
}
