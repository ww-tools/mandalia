import type { MouseEvent, ReactNode } from "react";
import { go } from "../data/url.ts";

interface Props {
  to: string;
  className?: string | undefined;
  current?: boolean;
  label?: string;
  children: ReactNode;
}

/** An ordinary address, followed without loading the page again. */
export function Link({ to, className, current = false, label, children }: Props) {
  const follow = (event: MouseEvent): void => {
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    go(to);
  };
  return (
    <a href={to} className={className} aria-current={current ? "page" : undefined} aria-label={label} onClick={follow}>
      {children}
    </a>
  );
}
