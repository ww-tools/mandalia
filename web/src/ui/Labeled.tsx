import type { ReactNode } from "react";

/** A visible name over a control. The control carries its own accessible name. */
export function Labeled({ name, children }: { name: ReactNode; children: ReactNode }) {
  return (
    <div className="labeled">
      <span className="small soft">{name}</span>
      {children}
    </div>
  );
}
