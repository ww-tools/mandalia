import { Link } from "petal";
import { Fragment, type ReactNode, useEffect, useRef, useState } from "react";
import type { FinishedDay } from "../../api/types/FinishedDay.ts";
import type { Point } from "../../api/types/Point.ts";
import type { Took } from "../../api/types/Took.ts";
import { go } from "../../data/url.ts";
import { useNarrow } from "../../parts/useNarrow.ts";
import { clockTime, day } from "../../words/time.ts";
import { count } from "../../words/words.ts";
import { byKind, KINDS, lasted, topOf } from "./figures.ts";

/** Every drawing is this high. */
const HEIGHT = 220;
const LEFT = 36;
const RIGHT = 16;
const TOP = 16;
const BOTTOM = 28;
const FLOOR = HEIGHT - BOTTOM;

function useWidth(): [React.RefObject<HTMLDivElement | null>, number] {
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(480);
  useEffect(() => {
    if (box.current === null) return;
    const watch = new ResizeObserver(([entry]) => entry !== undefined && entry.contentRect.width > 0 && setWidth(entry.contentRect.width));
    watch.observe(box.current);
    return () => watch.disconnect();
  }, []);
  return [box, width];
}

/** One part of the page: what it is, one sentence on what it shows, the drawing, and its figures as a table. */
export function Panel({
  title,
  says,
  children,
  head,
  rows,
}: {
  title: string;
  says: string;
  children?: ReactNode;
  head: readonly string[];
  rows: readonly (readonly ReactNode[])[];
}) {
  return (
    <section className="report-part">
      <div className="head">
        <h2>{title}</h2>
      </div>
      <p>{says}</p>
      <div className="drawing">{children}</div>
      {rows.length > 0 && (
        <details className="figures-table">
          <summary className="small">Show as a table</summary>
          <table>
            <thead>
              <tr>
                {head.map((h) => (
                  <th key={h} scope="col">
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((row, i) => (
                // biome-ignore lint/suspicious/noArrayIndexKey: rows of figures, never moved or edited
                <tr key={i}>
                  {row.map((cell, column) => (
                    <td key={head[column]} className="figures">
                      {cell}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </details>
      )}
    </section>
  );
}

/** A drawing over a count: four guides with their numbers. */
function Plot({ says, highest, children }: { says: string; highest: number; children: (width: number, y: (value: number) => number) => ReactNode }) {
  const [box, width] = useWidth();
  const top = topOf(highest);
  const y = (value: number): number => TOP + (1 - value / top) * (FLOOR - TOP);
  return (
    <div ref={box}>
      {/* biome-ignore lint/a11y/useSemanticElements: a fieldset cannot be a drawing, and role="img" would hide its links */}
      <svg width={width} height={HEIGHT} role="group" aria-label={says}>
        {[0, 1, 2, 3, 4].map((n) => (
          <g key={n}>
            <line x1={LEFT} x2={width} y1={y((top / 4) * n)} y2={y((top / 4) * n)} className={n === 0 ? "axis" : "guide"} />
            <text x={LEFT - 8} y={y((top / 4) * n) + 5} textAnchor="end">
              {(top / 4) * n}
            </text>
          </g>
        ))}
        {children(width, y)}
      </svg>
    </div>
  );
}

const hourOfWeek = new Intl.DateTimeFormat(undefined, { weekday: "short", hour: "numeric" });

export function pointName(at: string, unit: string): string {
  return unit === "hour" ? hourOfWeek.format(new Date(at)) : day(new Date(at));
}

/** How many labels fit beside each other. */
const every = (items: number, width: number): number => Math.max(1, Math.ceil(items / Math.max(1, Math.floor((width - LEFT) / 104))));

/** All known work and the finished part of it, as two areas. What shows of the first is still open. */
export function OverChart({ says, over, unit }: { says: string; over: readonly Point[]; unit: string }) {
  return (
    <>
      <Plot says={says} highest={Math.max(1, ...over.map((p) => p.known))}>
        {(width, y) => {
          const x = (i: number): number => LEFT + (i / Math.max(1, over.length - 1)) * (width - LEFT - RIGHT);
          const area = (value: (p: Point) => number): string =>
            `M${x(0)} ${y(0)}${over.map((p, i) => `L${x(i).toFixed(1)} ${y(value(p)).toFixed(1)}`).join("")}L${x(over.length - 1)} ${y(0)}Z`;
          const step = every(over.length, width);
          return (
            <>
              <path className="of-open" d={area((p) => p.known)} />
              <path className="of-finished" d={area((p) => p.finished)} />
              {over.map((p, i) =>
                // Counted back from now, so that the newest point is named.
                (over.length - 1 - i) % step === 0 && x(i) > LEFT + 20 ? (
                  <text key={p.at} x={x(i)} y={HEIGHT - 8} textAnchor={i === over.length - 1 ? "end" : "middle"}>
                    {pointName(p.at, unit)}
                  </text>
                ) : null,
              )}
            </>
          );
        }}
      </Plot>
      <ul className="key small">
        <li>
          <i className="tone-mark of-finished" />
          Finished
        </li>
        <li>
          <i className="tone-mark of-open" />
          Still open
        </li>
      </ul>
    </>
  );
}

/** What was finished each day, stacked by kind. Pointing at a day lists its tickets; pressing opens them. */
export function DoneChart({ says, days, open }: { says: string; days: readonly FinishedDay[]; open: (day: FinishedDay) => string }) {
  const [at, setAt] = useState<string | null>(null);
  const touch = useRef(false);
  const shown = days.find((d) => d.day === at);
  // Days are too narrow to be links under a finger (44 px): there the listed tickets are the links.
  const Day = useNarrow("(pointer: coarse)") ? "g" : "a";
  return (
    <>
      <Plot says={says} highest={Math.max(1, ...days.map((d) => d.tickets.length))}>
        {(width, y) => {
          const slot = (width - LEFT) / days.length;
          const bar = Math.max(2, Math.min(slot * 0.7, 48));
          const step = every(days.length, width);
          return days.map((d, i) => {
            const middle = LEFT + slot * (i + 0.5);
            let below = 0;
            return (
              <g key={d.day}>
                {(days.length - 1 - i) % step === 0 && (
                  <text x={Math.min(middle, width - 24)} y={HEIGHT - 8} textAnchor="middle">
                    {day(d.day)}
                  </text>
                )}
                <Day
                  href={Day === "g" || d.tickets.length === 0 ? undefined : open(d)}
                  className={d.day === at ? "day chosen" : "day"}
                  aria-label={d.tickets.length === 0 ? undefined : `${day(d.day)}: ${count(d.tickets.length, "ticket")} finished`}
                  onPointerDown={(event) => {
                    // A finger cannot point without pressing: its first press on a day only shows it.
                    touch.current = event.pointerType === "touch" && at !== d.day;
                  }}
                  onPointerEnter={() => setAt(d.day)}
                  onFocus={() => setAt(d.day)}
                  onClick={(event: React.MouseEvent) => {
                    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey) return;
                    event.preventDefault();
                    setAt(d.day);
                    if (!touch.current && d.tickets.length > 0) go(open(d));
                    touch.current = false;
                  }}>
                  <rect className="slot" x={LEFT + slot * i} width={slot} y={TOP} height={FLOOR - TOP} />
                  {KINDS.map((kind) => {
                    const many = d.tickets.filter((t) => t.kind === kind.id).length;
                    below += many;
                    return many === 0 ? null : (
                      <rect key={kind.id} className={`kind-${kind.id}`} x={middle - bar / 2} width={bar} y={y(below)} height={y(below - many) - y(below)} />
                    );
                  })}
                </Day>
              </g>
            );
          });
        }}
      </Plot>
      <ul className="key small">
        {KINDS.map((k) => (
          <li key={k.id}>
            <i className={`tone-mark kind-${k.id}`} />
            {k.many[0]?.toUpperCase() + k.many.slice(1)}
          </li>
        ))}
      </ul>
      <div className="pointed" aria-live="polite">
        {shown === undefined ? (
          <p className="soft small">Point at a day to see its tickets.</p>
        ) : shown.tickets.length === 0 ? (
          <p className="soft">Nothing was finished on {day(shown.day)}.</p>
        ) : (
          <>
            <p>
              <strong>{day(shown.day)}</strong>: {byKind(shown.tickets)}
            </p>
            <ul>
              {shown.tickets.slice(0, 5).map((t) => (
                <li key={t.key}>
                  <Link go={go} href={`/ticket/${t.key}`}>
                    {t.key} {t.title}
                  </Link>
                </li>
              ))}
            </ul>
            <Link go={go} href={open(shown)} className="button">
              {shown.tickets.length === 1 ? "Open it in the list" : `Open all ${shown.tickets.length} in the list`}
            </Link>
          </>
        )}
      </div>
    </>
  );
}

const DOT = 14;
const MARKS = [1 / 12, 1 / 4, 1 / 2, 1, 2, 4, 8, 12, 24, 72, 168, 336, 720, 2160, 4320];

/** One dot for every finished ticket, along how long it took. A press near a dot opens it. */
export function TookChart({ says, took, middle, slow }: { says: string; took: readonly Took[]; middle: number; slow: number }) {
  const [box, width] = useWidth();
  // Each step to the right is so many times longer, or a few slow tickets would push all others into a heap.
  const least = (hours: number): number => Math.max(1 / 60, hours);
  const from = Math.log(least(took[0]?.hours ?? 1) / 2);
  const to = Math.log(least(took.at(-1)?.hours ?? 1) * 2);
  const room = width - 2 * RIGHT;
  const x = (hours: number): number => RIGHT + ((Math.log(least(hours)) - from) / (to - from)) * room;
  let labelled = Number.NEGATIVE_INFINITY;
  const marks = MARKS.filter((hours) => {
    const at = x(hours);
    if (at < RIGHT || at > width - RIGHT || at - labelled < 56) return false;
    labelled = at;
    return true;
  });
  // Dots that would lie on each other are piled.
  const piles = new Map<number, number>();
  const places = took.map((t) => {
    const column = Math.round(x(t.hours) / DOT);
    const level = piles.get(column) ?? 0;
    piles.set(column, level + 1);
    return { t, cx: column * DOT, level };
  });
  const rise = Math.min(DOT, (FLOOR - 48) / Math.max(1, ...piles.values()));
  const dots = places.map((p) => ({ ...p, cy: FLOOR - DOT / 2 - 2 - p.level * rise }));
  const nearest = (event: React.MouseEvent<SVGSVGElement>): void => {
    if ((event.target as Element).closest("a") !== null) return;
    const at = event.currentTarget.getBoundingClientRect();
    const away = (d: { cx: number; cy: number }): number => Math.hypot(d.cx - (event.clientX - at.left), d.cy - (event.clientY - at.top));
    const [best] = [...dots].sort((a, b) => away(a) - away(b));
    if (best !== undefined && away(best) < 24) go(`/ticket/${best.t.key}`);
  };
  return (
    <div ref={box}>
      {/* biome-ignore lint/a11y/useKeyWithClickEvents: every dot is a link of its own for the keyboard */}
      {/* biome-ignore lint/a11y/useSemanticElements: a fieldset cannot be a drawing, and role="img" would hide its links */}
      <svg width={width} height={HEIGHT} role="group" aria-label={says} onClick={nearest}>
        <line x1={0} x2={width} y1={FLOOR} y2={FLOOR} className="axis" />
        {marks.map((hours) => (
          <g key={hours}>
            <line x1={x(hours)} x2={x(hours)} y1={FLOOR} y2={FLOOR + 4} className="axis" />
            <text x={x(hours)} y={HEIGHT - 8} textAnchor="middle">
              {hours === 168 ? "1 week" : hours === 720 ? "1 month" : lasted(hours)}
            </text>
          </g>
        ))}
        {[
          { at: middle, words: `Middle: ${lasted(middle)}`, y: 12 },
          { at: slow, words: `9 of 10: within ${lasted(slow)}`, y: 30 },
        ].map((mark) => (
          <g key={mark.words}>
            <line x1={x(mark.at)} x2={x(mark.at)} y1={mark.y + 4} y2={FLOOR} className="mark-line" />
            <text className="told" x={x(mark.at)} y={mark.y} textAnchor={x(mark.at) > width / 2 ? "end" : "start"}>
              {mark.words}
            </text>
          </g>
        ))}
        {dots.map(({ t, cx, cy }) => (
          <a
            key={t.key}
            href={`/ticket/${t.key}`}
            aria-label={`${t.key} ${t.title}: ${lasted(t.hours)}`}
            data-tip={`${t.key} ${t.title}: ${lasted(t.hours)}`}
            onClick={(event) => {
              if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey) return;
              event.preventDefault();
              go(`/ticket/${t.key}`);
            }}>
            {/* As high as a link has to be; a press beside the dot goes to whichever dot is nearest. */}
            <rect className="reach" x={cx - 22} y={cy - 22} width={44} height={44} />
            <circle className={t.hours > slow ? "dot slow" : "dot of-finished"} cx={cx} cy={cy} r={6} />
          </a>
        ))}
      </svg>
    </div>
  );
}

/** What a drawing can count. Each has one color on the whole page (`.of-…` in reports.css), so a color is never chosen for a chart. */
type Counted = "finished" | "open" | "stopped" | "claude";

export interface BarRow {
  name: string;
  /** A line for each figure, colored by what it counts, with its words beside it. */
  lines: readonly { of: Counted; value: number; words: string }[];
  /** Its place, when it has one. */
  href?: string;
  here?: boolean;
}

/** Rows with their figures as lines, a link where there is a place to lead to. The longest line is `most`, or the highest figure. */
export function Bars({ rows, most = Math.max(1, ...rows.flatMap((r) => r.lines.map((l) => l.value))) }: { rows: readonly BarRow[]; most?: number }) {
  return (
    <ul className="bars">
      {rows.map((r) => {
        const inside = (
          <>
            <span className="bar-name" style={{ gridRow: `span ${r.lines.length}` }}>
              {r.name}
            </span>
            {r.lines.map((l) => (
              <Fragment key={l.of}>
                <span className="bar-line" aria-hidden="true">
                  <span className={`of-${l.of}`} style={{ width: `${(l.value / most) * 100}%` }} />
                </span>
                <span className="figures">{l.words}</span>
              </Fragment>
            ))}
          </>
        );
        const look = r.here === true ? "bar-row here" : "bar-row";
        return (
          <li key={r.name}>
            {r.href === undefined ? (
              <div className={look}>{inside}</div>
            ) : (
              <Link go={go} href={r.href} className={look}>
                {inside}
              </Link>
            )}
          </li>
        );
      })}
    </ul>
  );
}

export function pointWords(at: string, unit: string): string {
  return unit === "hour" ? `${day(new Date(at))}, ${clockTime(at)}` : unit === "week" ? `Week of ${day(new Date(at))}` : day(new Date(at));
}
