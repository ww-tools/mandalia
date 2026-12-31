import { useRef } from "react";
import { Button, Link, When } from "../../../../vendor/petal/ui";
import type { ProductDetail } from "../../api/shapes.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import { fetched, useQuery } from "../../data/cache.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { count } from "../../words/words.ts";
import { FinishedTrack, MilestoneBar, MilestoneEnd, ProgressWords, progressWords, TicketTrack, told, Versions } from "./Chart.tsx";
import type { Ends } from "./ends.ts";
import { type Bar, groupsOf, type Row, rowsOf } from "./model.ts";
import { useRoom } from "./room.ts";
import type { View } from "./view.ts";

interface Props {
  product: ProductCard;
  /** What is drawn, and all there is, which says how long a milestone is. */
  bars: ReadonlyMap<string, Bar>;
  reckoned: ReadonlyMap<string, Bar>;
  /** The days of the milestones that are being saved. */
  moving: ReadonlyMap<number, string | null>;
  view: View;
  address: Address;
  folds: ReadonlyMap<string, boolean>;
  fold: (key: string, open: boolean) => void;
  /** More than one product is shown, so each is one row until it is opened. */
  many: boolean;
  chain: ReadonlySet<string>;
  keep: ReadonlySet<string>;
  onEnd: (change: Ends) => void;
}

function summary(bars: readonly Bar[]): string {
  const building = bars.filter((b) => b.tone === "building" || b.tone === "needs").length;
  const next = bars.filter((b) => b.tone === "next").length;
  return `${bars.length - building - next} finished, ${building} being built, ${next} to come`;
}

export function ProductRows({ product, bars, reckoned, moving, view, address, folds, fold, many, chain, keep, onEnd }: Props) {
  const loaded = useQuery<ProductDetail>(`/products/${product.key}`);
  const wanted = Number(address.query.get("milestone"));
  const open = !many || (folds.get(product.key) ?? [...bars.keys()].some((key) => keep.has(key)));
  const list = useRef<HTMLUListElement>(null);
  const drawn = `${wanted} ${loaded.kind} ${[...bars].map(([key, b]) => key + b.tone).join()}`;
  const room = useRoom(list, drawn, folds.size > 0);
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
            <Button kind="bare" className="tl-fold" expanded={row.open} onPress={() => fold(row.fold, !row.open)}>
              {row.open ? "Show fewer" : `${row.count} more ${row.begun ? "open" : "to come"}`}
            </Button>
          </span>
          <div className="tl-track" />
        </li>
      );
    const { group } = row;
    if (row.kind === "finished")
      return (
        <li key={row.key} className="tl-row done-row">
          <span className="tl-name">
            <Button kind="bare" className="tl-fold" expanded={row.open} onPress={() => fold(row.key, !row.open)}>
              {count(group.done.length, "finished ticket")}
            </Button>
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
            <Button kind="bare" className="tl-fold" expanded={row.open} onPress={() => fold(row.key, !row.open)}>
              {name}
            </Button>
          </h3>
          {/* On a phone the words stand beside the name, so that the drawing under it can be low. */}
          {view.narrow && <p className="small soft figures">{progressWords(group)}</p>}
        </div>
        <div className="tl-track">
          {!view.narrow && <ProgressWords group={group} view={view} />}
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
          const milestones = detail.milestones
            .filter((m) => wanted === 0 || m.id === wanted)
            .map((m) => (moving.has(m.id) ? { ...m, due_on: moving.get(m.id) ?? null } : m));
          const groups = groupsOf(milestones, wanted === 0 ? bars : new Map([...bars].filter(([, b]) => b.ticket.milestone_id === wanted)), reckoned);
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
                    <Button kind="bare" className="tl-fold small" expanded={open} onPress={() => fold(product.key, !open)}>
                      {open ? "Close" : "Open"}
                      <span className="unseen"> {product.name}</span>
                    </Button>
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
              {open && <ul ref={list}>{rowsOf(groups, folds, room, keep).map(draw)}</ul>}
            </>
          );
        }}
      </When>
    </section>
  );
}
