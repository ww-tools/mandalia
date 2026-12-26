import { type ReactNode, useState } from "react";
import { useNow } from "../words/time.ts";
import "./ui.css";

/** The words of a button that is at work. After a second they give way to the seconds, in the same space. */
export function Busy({ children }: { children: ReactNode }) {
  const [since] = useState(() => Date.now());
  const seconds = Math.floor((useNow() - since) / 1000);
  if (seconds < 1) return children;
  return (
    <span className="busy">
      <span>{children}</span>
      <span className="figures">{seconds} s</span>
      <span className="track open-ended" aria-hidden="true">
        <span />
      </span>
    </span>
  );
}
