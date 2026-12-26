import { useId } from "react";
import { type MarkShape, PEONY } from "./peony.ts";
import "./peony.css";

/** Below this size the ink wash loses its petals, so the cut-paper drawing is used. */
const SMALL = 32;

function Shape({ shape, wash }: { shape: MarkShape; wash: boolean }) {
  const role = shape.role ?? "none";
  const className = `mark-${role}${wash && role !== "leaf" ? " mark-wash" : ""}${shape.s === undefined ? "" : ` mark-line-${shape.s}`}`;
  if (shape.t === "c") return <circle cx={shape.cx} cy={shape.cy} r={shape.r} className={className} fillOpacity={shape.o} />;
  return (
    <path
      d={shape.d}
      transform={shape.tr}
      className={className}
      fillOpacity={shape.o}
      strokeWidth={shape.sw}
      strokeLinecap={shape.cap === 1 ? "round" : undefined}
    />
  );
}

/** The owner's peony. It is decoration beside words, so it is hidden from screen readers. `opening` moves it while something is awaited. */
export function Peony({ size, opening = false }: { size: number; opening?: boolean }) {
  const id = useId();
  const small = size < SMALL;
  const drawing = PEONY[small ? "a4" : "a1"];
  return (
    <svg aria-hidden="true" width={size} height={size} viewBox="0 0 200 200" className={opening ? "mark mark-opening" : "mark"}>
      {!small && (
        <filter id={id} x="-10%" y="-10%" width="120%" height="120%">
          <feTurbulence type="fractalNoise" baseFrequency="0.03" numOctaves={2} seed={7} result="n" />
          <feDisplacementMap in="SourceGraphic" in2="n" scale={drawing.filter?.scale ?? 0} xChannelSelector="R" yChannelSelector="G" />
        </filter>
      )}
      {([1, 2, 0] as const).map((group) => (
        <g key={group} filter={small || group === 0 ? undefined : `url(#${id})`}>
          {drawing.shapes.map((shape, i) => (shape.g === group ? <Shape key={`${group}-${String(i)}`} shape={shape} wash={!small} /> : null))}
        </g>
      ))}
    </svg>
  );
}
