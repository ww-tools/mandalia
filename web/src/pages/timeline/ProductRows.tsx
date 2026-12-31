import { Link, When } from "../../../../vendor/petal/ui";
import type { ProductDetail } from "../../api/shapes.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import { fetched, useQuery } from "../../data/cache.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { count } from "../../words/words.ts";
import { FinishedTrack, MilestoneBar, MilestoneEnd, ProgressWords, TicketTrack, told, Versions } from "./Chart.tsx";
import { type Bar, groupsOf, type Row, rowsOf } from "./model.ts";
import type { View } from "./view.ts";

export interface Ends {
  product: string;
  id: number;
  name: string;
  /** The day it had before. */
  before: string | null;
  day: string | null;
}

interface Props {
  product: ProductCard;
  bars: ReadonlyMap<string, Bar>;
  view: View;
  address: Address;
  folds: ReadonlyMap<string, boolean>;
  fold: (key: string, open: boolean) => void;
  /** More than one product is shown, so each is one row until it is opened. */
  many: boolean;
  limit: number;
  chain: ReadonlySet<string>;
  keep: ReadonlySet<string>;
  onEnd: (change: Ends) => void;
}

function summary(bars: readonly Bar[]): string {
  const building = bars.filter((b) => b.tone === "building" || b.tone === "needs").length;
  const next = bars.filter((b) => b.tone === "next").length;
  return `${bars.length - building - next} finished, ${building} being built, ${next} to come`;
}

export function ProductRows({ product, bars, view, address, folds, fold, many, limit, chain, keep, onEnd }: Props) {
  const loaded = useQuery<ProductDetail>(`/products/${product.key}`);
  const wanted = Number(address.query.get("milestone"));
  const open = !many || (folds.get(product.key) ?? [...bars.keys()].some((key) => keep.has(key)));
  const to = (key: string): string => withQuery(address, { ticket: key });
  const stepsBack = (key: string): string => (chain.size > 1 && !chain.has(key) ? " back" : "");

  const draw = (row: Row) => {
    if (row.kind === "ticket") {
      const t = row.bar.ticket;
      return (
        // biome-ignore lint/a11y/useKeyWithClickEvents: the name inside is the same link for the keyboard
        <li
          key={row.key}
          className={`tl-row one pressable${row.key === address.query.get("ticket") ? " chosen" : ""}${stepsBack(row.key)}`}
          data-key={row.key}
          onClick={(event) => event.target instanceof Element && event.target.closest("a") === null && go(to(row.key))}>
          <span className="tl-name">
            <Link go={go} href={to(t.key)} className="time-name" aria-description={told(row.bar)}>
              {t.title}
            </Link>
          </span>
          <TicketTrack bar={row.bar} view={view} />
        </li>
      );
    }
    if (row.kind === "more")
      return (
        <li key={row.key} className="tl-row more-row">
          <span className="tl-name">
            <button type="button" className="button bare tl-fold" aria-expanded={row.open} onClick={() => fold(row.fold, !row.open)}>
              {row.open ? "Show fewer" : `${row.count} more to come`}
            </button>
          </span>
          <div className="tl-track" />
        </li>
      );
    const { group } = row;
    if (row.kind === "finished")
      return (
        <li key={row.key} className="tl-row done-row">
          <span className="tl-name">
            <button type="button" className="button bare tl-fold" aria-expanded={row.open} onClick={() => fold(row.key, !row.open)}>
              {count(group.done.length, "finished ticket")}
            </button>
          </span>
          <FinishedTrack bars={group.done} view={view} open={(key) => go(to(key))} />
        </li>
      );
    const m = group.milestone;
    const name = m?.name ?? "In no milestone";
    return (
      <li key={row.key} className={`tl-row group${chain.size > 1 ? " back" : ""}`}>
        <div className="tl-name">
          <h3>
            <button type="button" className="button bare tl-fold" aria-expanded={row.open} onClick={() => fold(row.key, !row.open)}>
              {name}
            </button>
          </h3>
        </div>
        <div className="tl-track">
          <ProgressWords group={group} view={view} />
          <MilestoneBar group={group} view={view} />
          {m !== null && m.finished_at === null && group.span !== null && (
            <MilestoneEnd
              milestone={m}
              end={group.span.to}
              view={view}
              onMove={(day) => onEnd({ product: product.key, id: m.id, name: m.name, before: m.due_on, day })}
            />
          )}
        </div>
      </li>
    );
  };

  return (
    <section className="tl-product" aria-label={product.name}>
      <When {...fetched(loaded)} rows={6} height={44}>
        {(detail) => {
          const groups = groupsOf(
            detail.milestones.filter((m) => wanted === 0 || m.id === wanted),
            wanted === 0 ? bars : new Map([...bars].filter(([, b]) => b.ticket.milestone_id === wanted)),
          );
          return (
            <>
              <div className="tl-row product">
                <div className="tl-name">
                  <h2>
                    <Link go={go} href={`/products/${product.key}`}>
                      {product.name}
                    </Link>
                  </h2>
                  {many ? (
                    <button type="button" className="button bare tl-fold small" aria-expanded={open} onClick={() => fold(product.key, !open)}>
                      {open ? "Close" : "Open"}
                      <span className="unseen"> {product.name}</span>
                    </button>
                  ) : (
                    <Link go={go} href={`/products/${product.key}/milestones`} className="small">
                      Change the milestones
                    </Link>
                  )}
                  {many && !open && <p className="small soft figures">{summary([...bars.values()])}</p>}
                </div>
                <div className="tl-track">
                  <div className="tl-marks">
                    <Versions product={product.key} releases={detail.releases} view={view} />
                  </div>
                  {/* Folded, each milestone has a line of its own, or those of the same days would hide each other. */}
                  {many &&
                    !open &&
                    groups.map((g) => (
                      <div key={g.key} className="tl-lane">
                        <MilestoneBar group={g} view={view} />
                      </div>
                    ))}
                </div>
              </div>
              {open && <ul>{rowsOf(groups, folds, limit, keep).map(draw)}</ul>}
            </>
          );
        }}
      </When>
    </section>
  );
}
