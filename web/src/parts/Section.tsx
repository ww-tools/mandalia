import type { ReactNode } from "react";
import "./section.css";

/** One ruled part of a page: its name on the left, its controls on the right. */
export function Section({
  name,
  unnamed = false,
  children,
}: {
  name: ReactNode /** The name over a choice is said here already. */;
  unnamed?: boolean;
  children: ReactNode;
}) {
  return (
    <section className="setting">
      <h2>{name}</h2>
      <div className={unnamed ? "stack unnamed" : "stack"}>{children}</div>
    </section>
  );
}
