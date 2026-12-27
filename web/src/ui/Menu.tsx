import { type KeyboardEvent, useId, useRef } from "react";
import "./ui.css";

export interface MenuItem {
  name: string;
  act: () => void;
}

/** A button that opens a short list of things to do. Works by pointer, by touch and by keyboard. */
export function Menu({ name, label, items }: { name: string; label: string; items: readonly MenuItem[] }) {
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);

  const place = (): void => {
    if (button.current === null || list.current === null) return;
    const at = button.current.getBoundingClientRect();
    const box = list.current.getBoundingClientRect();
    const below = at.bottom + box.height + 8 < innerHeight;
    list.current.style.top = `${below ? at.bottom + 2 : Math.max(8, at.top - box.height - 2)}px`;
    list.current.style.left = `${Math.max(8, Math.min(at.right - box.width, innerWidth - box.width - 8))}px`;
    // It grows from the button that opened it.
    list.current.style.transformOrigin = below ? "top right" : "bottom right";
    list.current.querySelector("button")?.focus();
  };

  const walk = (event: KeyboardEvent): void => {
    const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
    if (step === 0 || list.current === null) return;
    event.preventDefault();
    const all = [...list.current.querySelectorAll("button")];
    const at = all.findIndex((b) => b.matches(":focus"));
    all[(at + step + all.length) % all.length]?.focus();
  };

  return (
    <>
      <button ref={button} type="button" className="menu-button" popoverTarget={id} aria-label={label}>
        {name}
      </button>
      <div
        ref={list}
        id={id}
        popover="auto"
        role="menu"
        aria-label={label}
        className="menu"
        onKeyDown={walk}
        onToggle={(event) => event.newState === "open" && place()}>
        {items.map((item) => (
          <button
            key={item.name}
            type="button"
            role="menuitem"
            onClick={() => {
              list.current?.hidePopover();
              item.act();
            }}>
            {item.name}
          </button>
        ))}
      </div>
    </>
  );
}
