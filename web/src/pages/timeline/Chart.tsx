import { Link } from "../../../../vendor/petal/ui";
import type { Release } from "../../api/types/Release.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { day } from "../../words/time.ts";
import { listed, STATUS } from "../../words/words.ts";
import { type Row, rangeOf, type Span, ticksOf } from "./rows.ts";

function narrow(): boolean {
  return innerWidth < 700;
}

type Place = (at: number) => number;

/** Lines from the end of each ticket to those that wait for it. Drawn in a box one unit high for each row. */
function Waits({ rows, place, now }: { rows: readonly Row[]; place: Place; now: number }) {
  const at = new Map(rows.map((row, i) => [row.key, i]));
  const lines = rows.flatMap((row, i) => {
    if (row.kind !== "ticket" || row.ticket.status === "done") return [];
    return row.ticket.waits_for.flatMap((key) => {
      const from = at.get(key);
      const first = from === undefined ? undefined : rows[from];
      if (from === undefined || first === undefined) return [];
      const x = place(first.span?.to ?? now);
      const to = place(row.span?.from ?? now);
      return [{ key: `${key} ${row.key}`, d: `M${x} ${from + 0.5} H${Math.max(x, to) + 0.6} V${i + 0.5} H${to}` }];
    });
  });
  return (
    <svg className="waits" viewBox={`0 0 100 ${rows.length}`} preserveAspectRatio="none" aria-hidden="true">
      {lines.map((l) => (
        <path key={l.key} d={l.d} vectorEffect="non-scaling-stroke" />
      ))}
    </svg>
  );
}

function Bar({ span, place, name }: { span: Span; place: Place; name: string }) {
  return <span className={`bar ${name}`} style={{ left: `${place(span.from)}%`, width: `max(5px, ${place(span.to) - place(span.from)}%)` }} />;
}

function beside(t: Ticket): string {
  if (t.status === "done") return "";
  if (t.waits_for.length > 0) return `waits for ${listed(t.waits_for)}`;
  if (t.started_at !== null) return STATUS[t.status].toLowerCase();
  return t.status === "backlog" ? "in the backlog" : "not started";
}

function Track({ row, place, now }: { row: Row; place: Place; now: number }) {
  if (row.kind === "milestone")
    return (
      <div className="time">
        {row.span !== null && <Bar span={row.span} place={place} name="milestone" />}
        {row.span !== null && row.milestone?.due_on != null && (
          <span className="beside small" style={{ left: `${place(row.span.to)}%` }}>
            {day(row.milestone.due_on)}
          </span>
        )}
      </div>
    );
  // Late once the day is over here and in UTC, the days mandalia works with.
  const late = row.due !== null && row.due < now && (row.ticket.due_on ?? "") < new Date(now).toISOString().slice(0, 10);
  const words = beside(row.ticket);
  const end = place(row.span?.to ?? now);
  // A due date just after the bar would lie under the words, so they start after it.
  const start = row.due !== null && !late && place(row.due) - end < (narrow() ? 50 : 16) ? place(row.due) : end;
  return (
    <div className="time">
      {row.span !== null && <Bar span={row.span} place={place} name={row.ticket.status === "done" ? "finished" : "current"} />}
      {words !== "" && (
        <span className="beside small soft" style={{ left: `${start}%` }}>
          {words}
          {late && <span className="stuck">, late</span>}
        </span>
      )}
      {row.due !== null && (
        <span
          className={late ? "due late" : "due"}
          style={{ left: `${place(row.due)}%` }}
          data-tip={`Due ${row.ticket.due_on === null ? "" : day(row.ticket.due_on)}`}
        />
      )}
    </div>
  );
}

/** Where the versions of the chart's product are told of. */
interface Versions {
  product: string;
  releases: readonly Release[];
}

function Name({ row, address, product, releases }: { row: Row; address: Address } & Versions) {
  if (row.kind === "ticket") {
    const version = releases.find((r) => r.id === row.ticket.release_id);
    return (
      <span className="time-name">
        <Link go={go} href={withQuery(address, { ticket: row.key })}>
          {row.ticket.title}
        </Link>
        {version !== undefined && (
          <Link
            go={go}
            href={`/products/${product}/releases?open=${version.id}`}
            className="small soft figures time-version"
            aria-label={`Version ${version.name}`}>
            {version.name}
          </Link>
        )}
      </span>
    );
  }
  const m = row.milestone;
  return <h3 className="time-name">{m === null ? "In no milestone" : m.name}</h3>;
}

export function Chart({ rows, now, address, product, releases }: { rows: readonly Row[]; now: number; address: Address } & Versions) {
  const range = rangeOf(rows, now);
  const place: Place = (at) => ((at - range.from) / (range.to - range.from)) * 100;
  const chosen = address.query.get("ticket");
  const ticks = ticksOf(range, narrow() ? 3 : 8);
  return (
    <div className="chart">
      <div className="time-head small soft" aria-hidden="true">
        {ticks
          .filter((t) => Math.abs(place(t) - place(now)) > (narrow() ? 24 : 5))
          .map((t) => (
            <span key={t} style={{ left: `${place(t)}%` }}>
              {day(t)}
            </span>
          ))}
        <strong style={{ left: `${place(now)}%` }}>Today</strong>
      </div>
      <div className="time-lines" aria-hidden="true">
        {ticks.map((t) => (
          <i key={t} style={{ left: `${place(t)}%` }} />
        ))}
        <i className="today" style={{ left: `${place(now)}%` }} />
        <Waits rows={rows} place={place} now={now} />
      </div>
      <ul className="time-rows">
        {rows.map((row) => (
          // biome-ignore lint/a11y/useKeyWithClickEvents: the name inside is the same link for the keyboard
          <li
            key={row.key}
            className={row.kind === "ticket" ? `pressable${row.key === chosen ? " chosen" : ""}` : ""}
            onClick={(event) =>
              row.kind === "ticket" && event.target instanceof Element && event.target.closest("a") === null && go(withQuery(address, { ticket: row.key }))
            }>
            <Name row={row} address={address} product={product} releases={releases} />
            <Track row={row} place={place} now={now} />
          </li>
        ))}
      </ul>
    </div>
  );
}
