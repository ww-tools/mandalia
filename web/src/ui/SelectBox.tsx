import type { ChangeEvent, ReactNode } from "react";

interface Props {
  label: string;
  value: string | number;
  quiet: boolean;
  onPick: (value: string) => void;
  children: ReactNode;
}

/** The browser's own list, with the arrow drawn in the page's colors. */
export function SelectBox({ label, value, quiet, onPick, children }: Props) {
  return (
    <span className="select-box">
      <select
        className={quiet ? "select quiet" : "select"}
        aria-label={label}
        value={value}
        onChange={(event: ChangeEvent<HTMLSelectElement>) => onPick(event.target.value)}>
        {children}
      </select>
    </span>
  );
}
