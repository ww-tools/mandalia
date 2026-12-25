import { type ReactNode, useEffect, useRef, useState } from "react";
import type { Day } from "../../api/types/Day.ts";
import { day } from "../../words/time.ts";
import { topOf, type Week } from "./figures.ts";

const HEIGHT = 260;
const LEFT = 40;
const RIGHT = 44;
const TOP = 16;
const BOTTOM = 28;

function useWidth(): [React.RefObject<HTMLDivElement | null>, number] {
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(600);
  useEffect(() => {
    if (box.current === null) return;
    const watch = new ResizeObserver(([entry]) => entry !== undefined && setWidth(entry.contentRect.width));
    watch.observe(box.current);
    return () => watch.disconnect();
  }, []);
  return [box, width];
}

/** The figures behind a drawing, for anyone who would rather read them. */
function Figures({ head, rows }: { head: readonly [string, string]; rows: readonly (readonly [string, number])[] }) {
  return (
    <details className="figures-table">
      <summary className="small">Show as a table</summary>
      <table>
        <thead>
          <tr>
            <th scope="col">{head[0]}</th>
            <th scope="col">{head[1]}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(([name, value]) => (
            <tr key={name}>
              <td>{name}</td>
              <td className="figures">{value}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </details>
  );
}

interface FrameProps {
  title: string;
  says: string;
  highest: number;
  children: (at: { width: number; y: (value: number) => number }) => ReactNode;
  figures: ReactNode;
}

function Frame({ title, says, highest, children, figures }: FrameProps) {
  const [box, width] = useWidth();
  const top = topOf(highest);
  const y = (value: number): number => TOP + (1 - value / top) * (HEIGHT - TOP - BOTTOM);
  return (
    <figure>
      <div className="head">
        <h2>{title}</h2>
      </div>
      <div ref={box}>
        <svg width={width} height={HEIGHT} role="img" aria-label={says}>
          {[0, 1, 2, 3, 4].map((n) => (
            <g key={n}>
              <line x1={LEFT} x2={width} y1={y((top / 4) * n)} y2={y((top / 4) * n)} className={n === 0 ? "axis" : "guide"} />
              <text x={LEFT - 10} y={y((top / 4) * n) + 5} textAnchor="end">
                {(top / 4) * n}
              </text>
            </g>
          ))}
          {children({ width, y })}
        </svg>
      </div>
      {figures}
    </figure>
  );
}

export function LineChart({ title, days }: { title: string; days: readonly Day[] }) {
  const last = days.at(-1);
  const first = days[0];
  if (first === undefined || last === undefined) return null;
  const every = Math.max(1, Math.ceil(days.length / 6));
  return (
    <Frame
      title={title}
      says={`${title}: from ${first.left} on ${day(first.day)} to ${last.left} on ${day(last.day)}.`}
      highest={Math.max(...days.map((d) => d.left))}
      figures={<Figures head={["Day", "Points left"]} rows={days.map((d) => [day(d.day), d.left] as const)} />}>
      {({ width, y }) => {
        const x = (i: number): number => LEFT + 8 + (i / Math.max(1, days.length - 1)) * (width - LEFT - RIGHT);
        return (
          <>
            <path className="line" d={days.map((d, i) => `${i === 0 ? "M" : "L"}${x(i).toFixed(1)} ${y(d.left).toFixed(1)}`).join("")} />
            <circle className="line-end" cx={x(days.length - 1)} cy={y(last.left)} r={4.5} />
            <text className="told" x={x(days.length - 1) + 10} y={y(last.left) + 5}>
              {last.left}
            </text>
            {days.map((d, i) =>
              i % every === 0 ? (
                <text key={d.day} x={x(i)} y={HEIGHT - 6} textAnchor={i === 0 ? "start" : "middle"}>
                  {day(d.day)}
                </text>
              ) : null,
            )}
          </>
        );
      }}
    </Frame>
  );
}

export function BarChart({ title, weeks }: { title: string; weeks: readonly Week[] }) {
  const every = Math.max(1, Math.ceil(weeks.length / 7));
  return (
    <Frame
      title={title}
      says={`${title}: ${weeks.map((w) => `${w.finished} in the week from ${day(w.from)}`).join(", ")}.`}
      highest={Math.max(1, ...weeks.map((w) => w.finished))}
      figures={<Figures head={["Week from", "Points finished"]} rows={weeks.map((w) => [day(w.from), w.finished] as const)} />}>
      {({ width, y }) => {
        const slot = (width - LEFT) / weeks.length;
        const bar = Math.min(slot * 0.62, 72);
        return weeks.map((w, i) => {
          const middle = LEFT + slot * (i + 0.5);
          return (
            <g key={w.from}>
              <rect className="week" x={middle - bar / 2} width={bar} y={y(w.finished)} height={y(0) - y(w.finished)} />
              <text className="told" x={middle} y={y(w.finished) - 6} textAnchor="middle">
                {w.finished}
              </text>
              {i % every === 0 && (
                <text x={middle} y={HEIGHT - 6} textAnchor="middle">
                  {day(w.from)}
                </text>
              )}
            </g>
          );
        });
      }}
    </Frame>
  );
}
