import { useRef } from 'react';
import type { KeyboardEvent } from 'react';

export interface TabItem {
  id: string;
  label: string;
}

export interface TabsProps {
  /** Names the group of buttons for assistive technology. */
  label: string;
  items: readonly TabItem[];
  value: string;
  onChange: (id: string) => void;
  /** Smaller patch and text, as in the Activity tabs. */
  small?: boolean;
}

/**
 * Buttons with the highlighter patch behind the active one. They are toggle buttons (`aria-pressed`), since
 * they filter one page rather than switch panels. Left and Right move focus; Tab reaches each one too.
 */
export function Tabs({ label, items, value, onChange, small = false }: TabsProps): React.JSX.Element {
  const group = useRef<HTMLDivElement>(null);
  const onKey = (e: KeyboardEvent<HTMLDivElement>): void => {
    if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft' && e.key !== 'Home' && e.key !== 'End') return;
    const buttons = [...(group.current?.querySelectorAll<HTMLButtonElement>('button') ?? [])];
    const at = buttons.findIndex((b) => b === document.activeElement);
    if (at < 0) return;
    let next: number;
    if (e.key === 'ArrowRight') next = (at + 1) % buttons.length;
    else if (e.key === 'ArrowLeft') next = (at - 1 + buttons.length) % buttons.length;
    else if (e.key === 'Home') next = 0;
    else next = buttons.length - 1;
    e.preventDefault();
    buttons[next]?.focus();
  };
  return (
    <div ref={group} role="group" aria-label={label} className={`ui-tabs${small ? ' ui-tabs--small' : ''}`} onKeyDown={onKey}>
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          className="ui-tab"
          aria-pressed={item.id === value}
          onClick={() => {
            onChange(item.id);
          }}
        >
          <span className="ui-tab__patch">{item.label}</span>
        </button>
      ))}
    </div>
  );
}
