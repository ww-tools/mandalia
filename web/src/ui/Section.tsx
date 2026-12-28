import type { ReactNode } from "react";
import "./section.css";

/** One ruled part of a page: its name on the left, its controls on the right. */
export function Section({ name, children }: { name: ReactNode; children: ReactNode }) {
  return (
    <section className="setting">
      <h2>{name}</h2>
      <div className="stack">{children}</div>
    </section>
  );
}
