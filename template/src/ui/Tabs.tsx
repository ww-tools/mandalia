import { type KeyboardEvent, type ReactNode, useId, useState } from "react";
import "./ui.css";

interface Props<K extends string> {
  /** The name under which the open tab is kept in the address, so that reloading keeps it. */
  name: string;
  words: Record<K, string>;
  children: (open: K) => ReactNode;
}

export function Tabs<K extends string>({ name, words, children }: Props<K>) {
  const id = useId();
  const keys = Object.keys(words) as K[];
  const [open, setOpen] = useState<K | undefined>(() => {
    const kept = new URLSearchParams(location.search).get(name);
    return keys.find((k) => k === kept) ?? keys[0];
  });
  if (open === undefined) return null;

  const choose = (key: K): void => {
    setOpen(key);
    const url = new URL(location.href);
    url.searchParams.set(name, key);
    history.replaceState(history.state, "", url);
  };
  const walk = (event: KeyboardEvent<HTMLDivElement>): void => {
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    const next = keys[(keys.indexOf(open) + step + keys.length) % keys.length];
    if (step === 0 || next === undefined) return;
    event.preventDefault();
    choose(next);
    event.currentTarget.querySelector<HTMLElement>(`[data-key="${next}"]`)?.focus();
  };

  return (
    <div className="stack">
      <div className="tabs" role="tablist" onKeyDown={walk}>
        {keys.map((key) => (
          <button
            key={key}
            type="button"
            role="tab"
            id={`${id}-${key}`}
            data-key={key}
            aria-selected={key === open}
            aria-controls={`${id}-panel`}
            tabIndex={key === open ? 0 : -1}
            onClick={() => choose(key)}
          >
            {words[key]}
          </button>
        ))}
      </div>
      <div id={`${id}-panel`} role="tabpanel" aria-labelledby={`${id}-${open}`}>
        {children(open)}
      </div>
    </div>
  );
}
