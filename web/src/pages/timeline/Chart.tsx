import { type PointerEvent, type ReactNode, useState } from "react";
import { Link } from "../../../../vendor/petal/ui";
import type { MilestoneRow } from "../../api/types/MilestoneRow.ts";
import type { Release } from "../../api/types/Release.ts";
import { go } from "../../data/url.ts";
import { clockTime, DAY, day, dayOf } from "../../words/time.ts";
import { count, STATUS } from "../../words/words.ts";
import { type Bar, type Group, movedDay, type Span, ticksOf } from "./model.ts";
import { type View, xOf } from "./view.ts";

const when = (at: number): string => `${day(at)}, ${clockTime(at)}`;

/** Where a span is drawn, cut off a little outside what is seen. Null when none of it is. */
function place(view: View, span: Span, least: number): { left: number; width: number } | null {
  const from = xOf(view, span.from);
  const to = Math.max(xOf(view, span.to), from + least);
  if (to < 0 || from > view.width) return null;
  const left = Math.max(from, -8);
  return { left, width: Math.min(to, view.width + 8) - left };
}

function stateWords(bar: Bar): string {
  const said = bar.ticket.status === "done" ? "Finished" : STATUS[bar.ticket.status];
  return bar.late ? `${said}, late` : said;
}

/** All there is to say of a bar, for the pointer and for a screen reader. */
export function told(bar: Bar): string {
  const t = bar.ticket;
  const size = t.estimate === null ? "No size yet" : `Size ${t.estimate}`;
  const begun = t.started_at === null ? "Not begun" : `Begun ${when(Date.parse(t.started_at))}`;
  const end = bar.tone === "done" ? `Finished ${when(bar.to)}` : `Expected ${when(bar.to)}, an estimate`;
  return `${t.title}. ${stateWords(bar)}. ${size}. ${begun}. ${end}.`;
}

const look = (bar: Bar): string => `tl-bar ${bar.tone}${bar.late ? " late" : ""}`;

/** One ticket's bar with its state in words beside it, on the side that has room. */
export function TicketTrack({ bar, view }: { bar: Bar; view: View }) {
  const at = place(view, bar, 14);
  const start = xOf(view, bar.from);
  const end = Math.max(xOf(view, bar.to), start + 14);
  const after = view.width - end > (bar.late ? 150 : 100);
  return (
    <div className="tl-track">
      {at !== null && <span className={look(bar)} style={at} data-bar={bar.ticket.key} data-tip={told(bar)} />}
      {at !== null && (
        <span
          className={`tl-words small ${bar.late ? "stuck" : "soft"}`}
          style={after ? { left: Math.max(4, end + 6) } : { right: Math.max(4, view.width - start + 6) }}>
          {stateWords(bar)}
        </span>
      )}
    </div>
  );
}

/** The finished tickets of a milestone on one line, each to be pointed at. */
export function FinishedTrack({ bars, view, open }: { bars: readonly Bar[]; view: View; open: (key: string) => void }) {
  return (
    <div className="tl-track">
      {bars.map((bar) => {
        const at = place(view, bar, 8);
        if (at === null) return null;
        return (
          // biome-ignore lint/a11y/useKeyWithClickEvents: by keyboard the row is opened, and each name is a link
          // biome-ignore lint/a11y/noStaticElementInteractions: the same
          <span
            key={bar.ticket.key}
            className={look(bar)}
            style={at}
            data-bar={bar.ticket.key}
            data-key={bar.ticket.key}
            data-tip={told(bar)}
            onClick={() => open(bar.ticket.key)}
          />
        );
      })}
    </div>
  );
}

/** A milestone's progress in words, over its bar and in sight however far it was moved. */
export function ProgressWords({ group, view }: { group: Group; view: View }) {
  const from = group.span === null ? 0 : xOf(view, group.span.from);
  return (
    <p className="tl-progress small soft figures" style={{ marginLeft: Math.max(0, Math.min(from, view.width - 250)) }}>
      {progressWords(group)}
    </p>
  );
}

export function progressWords(g: Group): string {
  const m = g.milestone;
  if (m === null) return `${count(g.open.length, "ticket")} open, ${g.done.length} done`;
  if (m.finished_at !== null) return `Finished ${day(m.finished_at)}, ${count(m.done, "ticket")}`;
  if (m.open + m.done === 0) return "No tickets yet";
  return `${m.done} of ${m.open + m.done} done${m.building > 0 ? `, ${m.building} being built` : ""}`;
}

/** A milestone as one bar that fills with its progress. */
export function MilestoneBar({ group, view }: { group: Group; view: View }) {
  const m = group.milestone;
  const at = group.span === null ? null : place(view, group.span, 14);
  if (at === null) return null;
  const all = m === null ? group.done.length + group.open.length : m.done + m.open;
  const done = m === null ? group.done.length : m.done;
  const building = m === null ? group.open.filter((b) => b.tone !== "next").length : m.building;
  const share = (n: number) => ({ width: `${all === 0 ? 0 : (n / all) * 100}%` });
  return (
    <span className="tl-milestone" style={at} data-tip={`${m?.name ?? "In no milestone"}. ${progressWords(group)}.`}>
      <span className="done" style={share(done)} />
      <span className="building" style={share(building)} />
    </span>
  );
}

/** The end of a milestone, taken along to another day. By keyboard the arrows move it a day. */
export function MilestoneEnd({ milestone: m, end, view, onMove }: { milestone: MilestoneRow; end: number; view: View; onMove: (day: string) => void }) {
  const [drag, setDrag] = useState<{ x: number; days: number } | null>(null);
  // The last day is the one that ends where the bar ends.
  const last = m.due_on ?? new Date(end - DAY / 2).toLocaleDateString("sv");
  const earliest = m.starts_on ?? "";
  const to = (days: number): string => {
    // Never before its first day.
    return [earliest, movedDay(last, days)].sort()[1] ?? earliest;
  };
  const x = xOf(view, dayOf(to(drag?.days ?? 0)).getTime() + DAY);
  if (x < 0 || x > view.width) return null;
  const days = (event: PointerEvent, from: number): number => Math.round((event.clientX - from) / view.perDay);
  return (
    <>
      <button
        type="button"
        className="tl-end"
        style={{ left: x }}
        aria-label={`Last day of ${m.name}: ${day(to(0))}. Arrow keys move it.`}
        onPointerDown={(event) => {
          event.currentTarget.setPointerCapture(event.pointerId);
          setDrag({ x: event.clientX, days: 0 });
        }}
        onPointerMove={(event) => drag !== null && setDrag({ x: drag.x, days: days(event, drag.x) })}
        onPointerUp={(event) => {
          setDrag(null);
          if (drag !== null && to(days(event, drag.x)) !== last) onMove(to(days(event, drag.x)));
        }}
        onPointerCancel={() => setDrag(null)}
        onKeyDown={(event) => {
          if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
          event.preventDefault();
          event.stopPropagation();
          onMove(to(event.key === "ArrowLeft" ? -1 : 1));
        }}
      />
      {drag !== null && (
        <strong className="tl-words small" style={{ left: Math.min(x + 14, view.width - 90) }}>
          {day(to(drag.days))}
        </strong>
      )}
    </>
  );
}

/** The versions of a product as marks with their numbers. A number that would lie on the one before is left out. */
export function Versions({ product, releases, view }: { product: string; releases: readonly Release[]; view: View }) {
  const marks = releases
    .flatMap((r) => {
      const at = r.released_at !== null ? Date.parse(r.released_at) : r.due_on !== null ? dayOf(r.due_on).getTime() + DAY : null;
      return at === null ? [] : [{ r, x: xOf(view, at) }];
    })
    .filter(({ x }) => x >= 0 && x <= view.width)
    .sort((a, b) => b.x - a.x);
  let free = view.width + 100;
  return (
    <>
      {marks.map(({ r, x }) => {
        const named = free - x >= 52;
        if (named) free = x;
        const tip = r.released_at === null ? `Version ${r.name}, expected ${day(r.due_on ?? "")}` : `Version ${r.name}, ${when(Date.parse(r.released_at))}`;
        const name = `tl-version${r.released_at === null ? " expected" : ""}`;
        return named ? (
          <span key={r.id} className={name} style={{ left: Math.min(x, view.width - 48) }} data-tip={tip}>
            <Link go={go} href={`/products/${product}/releases?open=${r.id}`} className="small figures" aria-label={`Version ${r.name}`}>
              {r.name}
            </Link>
          </span>
        ) : (
          <span key={r.id} className={name} style={{ left: x }} data-tip={tip} />
        );
      })}
    </>
  );
}

export function Axis({ view, children }: { view: View; children?: ReactNode }) {
  const range = { from: view.left, to: view.left + (view.width / view.perDay) * DAY };
  const room = view.narrow ? 58 : 76;
  const today = xOf(view, view.now);
  return (
    <div className="time-head small soft">
      <div className="tl-name">{children}</div>
      <div className="tl-track" aria-hidden="true">
        {ticksOf(range, view.zoom, view.perDay, room).map((t) => {
          const x = xOf(view, t);
          const midnight = new Date(t).getHours() === 0;
          return (
            <span key={t} className="tl-tick" style={{ left: x }}>
              {Math.abs(x + 20 - today) > 48 && x < view.width - 44 ? (view.zoom === "hours" && !midnight ? clockTime(t) : day(t)) : ""}
            </span>
          );
        })}
        {today >= 0 && today <= view.width && (
          <strong className="tl-today-word" style={{ left: today }}>
            {view.zoom === "hours" ? "Now" : "Today"}
          </strong>
        )}
      </div>
    </div>
  );
}

export const LEGEND = (
  <ul className="tl-legend small soft" aria-label="What the colors say">
    {[
      ["done", "Finished"],
      ["building", "In progress or review"],
      ["needs", "Needs you"],
      ["next", "To do, as expected"],
      ["next late", "Late"],
    ].map(([tone, words]) => (
      <li key={tone}>
        <span className={`tl-key ${tone}`} aria-hidden="true" />
        {words}
      </li>
    ))}
  </ul>
);
