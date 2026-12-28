import { useEffect } from "react";
import type { ProductDetail, State } from "../../api/shapes.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import { useQuery } from "../../data/cache.ts";
import { type Address, go } from "../../data/url.ts";
import { Link } from "../../ui/Link.tsx";
import { SelectBox } from "../../ui/SelectBox.tsx";
import { Skeleton, When } from "../../ui/Waiting.tsx";
import { isKey, keysOf } from "../../words/words.ts";
import { HowItRuns } from "./HowItRuns.tsx";
import { Milestones, NamedThings } from "./NamedThings.tsx";
import { Overview } from "./Overview.tsx";
import { Versions } from "./Versions.tsx";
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

function Body({ part, card, detail, state }: { part: Part; card: ProductCard; detail: ProductDetail; state: State }) {
  const path = `/products/${card.key}`;
  switch (part) {
    case "overview":
      return <Overview product={card} detail={detail} usual={state.usual} />;
    case "milestones":
      return <Milestones productPath={path} milestones={detail.milestones} />;
    case "areas":
      return <NamedThings path={`${path}/components`} things={detail.components} what="area" />;
    case "releases":
      return <Versions path={`${path}/releases`} versions={detail.releases} />;
    case "how-it-runs":
      return <HowItRuns detail={detail} connected={state.github.connected} questions={state.questions} />;
  }
}

function OneProduct({ card, part, state }: { card: ProductCard; part: Part; state: State }) {
  const loaded = useQuery<ProductDetail>(`/products/${card.key}`);
  useEffect(() => localStorage.setItem(LAST, card.key), [card.key]);
  return (
    <main className="page product-page">
      <h1 className="unseen">{card.name}</h1>
      <div className="product-title">
        <SelectBox label="Product" value={card.key} quiet onPick={(key) => go(pageOf(key, part))}>
          {state.products.map((p) => (
            <option key={p.id} value={p.key}>
              {p.name}
            </option>
          ))}
        </SelectBox>
      </div>
      <nav className="tabs parts" aria-label={`Parts of ${card.name}`}>
        {keysOf(PARTS).map((key) => (
          <Link key={key} to={pageOf(card.key, key)} className="tab" current={key === part}>
            {PARTS[key]}
          </Link>
        ))}
      </nav>
      <h2 className="unseen">{PARTS[part]}</h2>
      <div className="stack">
        <When of={loaded} meanwhile={<Skeleton rows={8} height={64} />}>
          {(detail) => <Body part={part} card={card} detail={detail} state={state} />}
        </When>
      </div>
    </main>
  );
}

function Instead({ words, to, way }: { words: string; to: string; way: string }) {
  return (
    <main className="page">
      <h1>{words}</h1>
      <p className="gone">
        <Link to={to} className="button main">
          {way}
        </Link>
      </p>
    </main>
  );
}

export function ProductPage({ productKey, part, state }: { productKey: string | null; part: string; state: State }) {
  if (state.products.length === 0) return <Instead words="There are no products yet." to="/" way="Go to Home" />;
  if (productKey === null) return <MoveTo to={pageOf(lastKey(state) ?? "")} />;
  const card = state.products.find((p) => p.key === productKey);
  if (card === undefined) return <Instead words="There is no such product." to="/products" way="Show a product" />;
  return <OneProduct key={card.key} card={card} part={isKey(PARTS, part) ? part : "overview"} state={state} />;
}
