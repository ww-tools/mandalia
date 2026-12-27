import type { ReactNode } from "react";
import { useEffect, useState } from "react";
import type { Loaded } from "../data/cache.ts";
import "./ui.css";

/** Ruled lines where the rows will be. Shown only once a wait is long enough to notice. */
export function Skeleton({ rows, height = 44 }: { rows: number; height?: number }) {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    const timer = setInterval(() => setSeconds((s) => s + 1), 1000);
    return () => clearInterval(timer);
  }, []);
  return (
    <div className="skeleton" role="status">
      {Array.from({ length: rows }, (_, i) => (
        <div key={String(i)} style={{ height }}>
          <span style={{ width: `${72 - ((i * 17) % 40)}%` }} />
        </div>
      ))}
      {seconds >= 1 && <p className="small soft figures">Fetching it, {seconds} s</p>}
    </div>
  );
}

interface Props<T> {
  of: Loaded<T>;
  /** Has the shape of what will come. */
  meanwhile: ReactNode;
  children: (data: T) => ReactNode;
}

export function When<T>({ of, meanwhile, children }: Props<T>) {
  if (of.kind === "loading") return meanwhile;
  if (of.kind === "failed") return <p className="gone">{of.error.message}</p>;
  return children(of.data);
}
