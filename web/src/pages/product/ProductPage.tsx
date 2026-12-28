import { useEffect } from "react";
import { Link, Select, When } from "../../../../vendor/petal/ui";
import type { ProductDetail, State } from "../../api/shapes.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import { Under } from "../../app/under.tsx";
import { fetched, useQuery } from "../../data/cache.ts";
import { type Address, go } from "../../data/url.ts";
import { ProductMark } from "../../parts/ProductMark.tsx";
import { isKey, keysOf } from "../../words/words.ts";
import { TicketPanel } from "../ticket/TicketPanel.tsx";
import { HowItRuns } from "./HowItRuns.tsx";
import { Milestones } from "./Milestones.tsx";
import { NamedThings } from "./NamedThings.tsx";
import { Overview } from "./Overview.tsx";
import { Releases } from "./Releases.tsx";
import "./product.css";

const PARTS = {
  overview: "Overview",
  milestones: "Milestones",
  areas: "Areas",
  releases: "Releases",
  "how-it-runs": "How it runs",
} as const;

type Part = keyof typeof PARTS;

const LAST = "mandalia.product";

const pageOf = (key: string, part: Part = "overview"): string => `/products/${encodeURIComponent(key)}${part === "overview" ? "" : `/${part}`}`;

/** The product last looked at here, or else the first. */
function lastKey(state: State): string | null {
  const last = localStorage.getItem(LAST);
  return (state.products.find((p) => p.key === last || p.old_keys.includes(last ?? "")) ?? state.products[0])?.key ?? null;
}

/** Goes on to another address without leaving this one behind for the Back button. */
function MoveTo({ to }: { to: string }) {
  useEffect(() => go(to, "replace"), [to]);
  return null;
}

/** Product settings were once in Settings. Kept addresses still arrive. */
export function OldProductSettings({ state, address }: { state: State; address: Address }) {
  const key = address.query.get("product") ?? lastKey(state);
  return <MoveTo to={key === null ? "/products" : pageOf(key, "how-it-runs")} />;
}

function Body({ part, card, detail, state, address }: { part: Part; card: ProductCard; detail: ProductDetail; state: State; address: Address }) {
  const path = `/products/${card.key}`;
  switch (part) {
    case "overview":
      return <Overview product={card} detail={detail} usual={state.usual} />;
    case "milestones":
      return <Milestones product={card} milestones={detail.milestones} address={address} />;
    case "areas":
      return <NamedThings path={`${path}/components`} things={detail.components} what="area" />;
    case "releases":
      return <Releases detail={detail} address={address} />;
    case "how-it-runs":
      return <HowItRuns detail={detail} connected={state.github.connected} questions={state.questions} />;
  }
}

function OneProduct({ card, part, state, address }: { card: ProductCard; part: Part; state: State; address: Address }) {
  const loaded = useQuery<ProductDetail>(`/products/${card.key}`);
  useEffect(() => localStorage.setItem(LAST, card.key), [card.key]);
  return (
    <main className="with-panel">
      <div className="page product-page">
        <h1 className="unseen">{card.name}</h1>
        <Under>
          <div className="product-top">
            <div className="product-title unnamed">
              <ProductMark of={card.key} />
              <Select
                quiet
                label="Product"
                items={state.products.map((p) => ({ id: p.key, name: p.name }))}
                value={card.key}
                onChoose={(key) => go(pageOf(key, part))}
              />
            </div>
            <nav className="ways parts" aria-label={`Parts of ${card.name}`}>
              {keysOf(PARTS).map((key) => (
                <Link key={key} go={go} href={pageOf(card.key, key)} className="way" aria-current={key === part ? "page" : undefined}>
                  {PARTS[key]}
                </Link>
              ))}
            </nav>
          </div>
        </Under>
        <h2 className="unseen">{PARTS[part]}</h2>
        <div className="stack">
          <When {...fetched(loaded)} rows={8} height={64}>
            {(detail) => <Body part={part} card={card} detail={detail} state={state} address={address} />}
          </When>
        </div>
      </div>
      {(part === "milestones" || part === "releases") && <TicketPanel state={state} address={address} />}
    </main>
  );
}

function Instead({ words, to, way }: { words: string; to: string; way: string }) {
  return (
    <main className="page">
      <h1>{words}</h1>
      <p className="gone">
        <Link go={go} href={to} className="button main">
          {way}
        </Link>
      </p>
    </main>
  );
}

export function ProductPage({ productKey, part, state, address }: { productKey: string | null; part: string; state: State; address: Address }) {
  if (state.products.length === 0) return <Instead words="There are no products yet." to="/" way="Go to Home" />;
  if (productKey === null) return <MoveTo to={pageOf(lastKey(state) ?? "")} />;
  const card = state.products.find((p) => p.key === productKey);
  if (card === undefined) return <Instead words="There is no such product." to="/products" way="Show a product" />;
  return <OneProduct key={card.key} card={card} part={isKey(PARTS, part) ? part : "overview"} state={state} address={address} />;
}
