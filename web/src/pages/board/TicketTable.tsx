import type { Ticket } from "../../api/types/Ticket.ts";
import { attempt } from "../../data/cache.ts";
import { edit } from "../../data/tickets.ts";
import { type Address, withQuery } from "../../data/url.ts";
import { Link } from "../../ui/Link.tsx";
import { openRow } from "../../ui/openRow.ts";
import { Select } from "../../ui/Select.tsx";
import { ago, day, useMinute } from "../../words/time.ts";
import { CANNOT_START, listed, PRIORITY, STATUS, TYPE, WHO } from "../../words/words.ts";
import { COLUMNS, type ColumnName } from "./sort.ts";

interface Props {
  tickets: readonly Ticket[];
  address: Address;
  picked: ReadonlySet<string>;
  onPick: (keys: readonly string[], on: boolean) => void;
}

function Heading({ name, address }: { name: ColumnName; address: Address }) {
  const now = address.query.get("sort");
  const way = now === name ? "ascending" : now === `-${name}` ? "descending" : "none";
  const next = way === "none" ? name : way === "ascending" ? `-${name}` : null;
  return (
    <th scope="col" aria-sort={way} className={`col-${name}`}>
      <Link to={withQuery(address, { sort: next })}>
        {COLUMNS[name]}
        {way !== "none" && <span aria-hidden="true">{way === "ascending" ? " ↓" : " ↑"}</span>}
      </Link>
    </th>
  );
}

function Row({ ticket: t, address, picked, onPick, now }: { ticket: Ticket; address: Address; picked: boolean; onPick: Props["onPick"]; now: number }) {
  const to = withQuery(address, { ticket: t.key });
  return (
    <tr className={address.query.get("ticket") === t.key ? "chosen" : ""} onClick={openRow(to)}>
      <td className="col-pick">
        <label>
          <input
            type="checkbox"
            className="check"
            aria-label={`Choose ${t.key}`}
            checked={picked}
            onChange={(event) => onPick([t.key], event.target.checked)}
          />
        </label>
      </td>
      <td className="col-key soft">{t.key}</td>
      <td className="col-title">
        <Link to={to}>{t.title}</Link>
        {t.status !== "done" && t.waits_for.length > 0 && <span className="small stuck"> Waits for {listed(t.waits_for)}</span>}
        {t.cannot_start && <p className="small stuck">{CANNOT_START}</p>}
      </td>
      <td className={t.status === "needs_you" ? "col-status needs" : "col-status"}>{t.resolution === "dropped" ? "Dropped" : STATUS[t.status]}</td>
      <td className="col-priority">
        <Select
          quiet
          label={`Priority of ${t.key}`}
          words={PRIORITY}
          value={t.priority}
          onChoose={(priority) => void attempt(edit(t.key, { priority, version: t.version }))}
        />
      </td>
      <td className="col-who">{WHO[t.assignee]}</td>
      <td className="col-type">{TYPE[t.type]}</td>
      <td className="col-size figures">{t.estimate}</td>
      <td className="col-due">{t.due_on === null ? "" : day(t.due_on)}</td>
      <td className="col-changed soft figures">{ago(t.updated_at, now)}</td>
    </tr>
  );
}

export function TicketTable({ tickets, address, picked, onPick }: Props) {
  const now = useMinute();
  if (tickets.length === 0) return <p className="gone">No ticket matches these filters.</p>;
  const all = tickets.every((t) => picked.has(t.key));
  return (
    <div className="ticket-list">
      <table className="tickets">
        <thead>
          <tr>
            <th scope="col" className="col-pick">
              <label>
                <input
                  type="checkbox"
                  className="check"
                  aria-label="Choose every ticket shown"
                  checked={all}
                  onChange={(event) =>
                    onPick(
                      tickets.map((t) => t.key),
                      event.target.checked,
                    )
                  }
                />
              </label>
            </th>
            {(Object.keys(COLUMNS) as ColumnName[]).map((name) => (
              <Heading key={name} name={name} address={address} />
            ))}
          </tr>
        </thead>
        <tbody>
          {tickets.map((t) => (
            <Row key={t.id} ticket={t} address={address} picked={picked.has(t.key)} onPick={onPick} now={now} />
          ))}
        </tbody>
      </table>
    </div>
  );
}
