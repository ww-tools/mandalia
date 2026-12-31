import { useEffect, useRef, useState } from "react";
import { Button, Link, Select } from "../../../../vendor/petal/ui";
import type { ProductDetail, State } from "../../api/shapes.ts";
import type { SavedView } from "../../api/types/SavedView.ts";
import { attempt, dataOf, send, sends, useQuery } from "../../data/cache.ts";
import { FILTERS } from "../../data/tickets.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { AboutProduct } from "../../parts/AboutProduct.tsx";
import { day } from "../../words/time.ts";
import { isKey, PRIORITY, STATUS, TYPE, WHO, type Words } from "../../words/words.ts";
import "./filters.css";

const TYPING_MS = 250;

function Search({ address }: { address: Address }) {
  const asked = address.query.get("q") ?? "";
  const [words, setWords] = useState(asked);
  const latest = useRef(address);
  latest.current = address;
  // The address wins when it changes by other means: Back, or a saved view.
  useEffect(() => setWords(asked), [asked]);
  useEffect(() => {
    if (words === (latest.current.query.get("q") ?? "")) return;
    const timer = setTimeout(() => go(withQuery(latest.current, { q: words }), "replace"), TYPING_MS);
    return () => clearTimeout(timer);
  }, [words]);
  return (
    <input /* petal: Field has no placeholder, and this box has no name in sight */
      type="search"
      className="field search"
      aria-label="Search"
      placeholder="Search"
      value={words}
      onChange={(event) => setWords(event.target.value)}
    />
  );
}

function OneOf<K extends string>({ address, name, label, empty, words }: { address: Address; name: string; label: string; empty: string; words: Words<K> }) {
  const value = address.query.get(name) ?? "";
  return <Select label={label} words={words} value={isKey(words, value) ? value : ""} empty={empty} onChoose={(v) => go(withQuery(address, { [name]: v }))} />;
}

/** What a saved view keeps: the filters and the order, not the open ticket. */
function viewQuery(address: Address): string {
  const kept = new URLSearchParams();
  for (const name of [...FILTERS, "sort"]) {
    const value = address.query.get(name);
    if (value !== null) kept.set(name, value);
  }
  return kept.toString();
}

function Views({ address }: { address: Address }) {
  const views = dataOf(useQuery<SavedView[]>("/views")) ?? [];
  const [naming, setNaming] = useState(false);
  const [name, setName] = useState("");
  const query = viewQuery(address);
  const current = views.find((v) => v.query === query);

  if (naming)
    return (
      <form
        className="across"
        onSubmit={sends(async () => {
          await send("POST", "/views", { name, query }, ["state"]);
          setNaming(false);
        })}>
        <input /* petal: Field has no placeholder, and cannot take the focus as it appears */
          className="field view-name"
          autoFocus
          aria-label="Name of this view"
          placeholder="Name of this view"
          value={name}
          onChange={(event) => setName(event.target.value)}
        />
        <Button submit>Keep view</Button>
      </form>
    );
  const pick = (chosen: string): void => {
    const view = views.find((v) => String(v.id) === chosen);
    if (chosen === "keep") setNaming(true);
    else if (chosen === "drop" && current !== undefined) void attempt(send("DELETE", `/views/${current.id}`, undefined, ["state"]));
    else go(view === undefined ? address.path : `${address.path}?${view.query}`);
  };
  return (
    <Select
      label="Saved views"
      empty="Saved views"
      items={[
        ...views.map((v) => ({ id: String(v.id), name: v.name })),
        ...(current === undefined && query !== "" ? [{ id: "keep", name: "Keep this view…" }] : []),
        ...(current === undefined ? [] : [{ id: "drop", name: `Forget “${current.name}”` }]),
      ]}
      value={current === undefined ? "" : String(current.id)}
      onChoose={pick}
    />
  );
}

export function ProductSelect({ state, address }: { state: State; address: Address }) {
  const key = address.query.get("product") ?? "";
  return (
    <Select
      label="Product"
      items={state.products.map((p) => ({ id: p.key, name: p.name }))}
      empty="All products"
      value={key}
      onChoose={(chosen) => go(withQuery(address, { product: chosen, milestone: null, release: null, area: null, ticket: null, only: null, finished: null }))}
    />
  );
}

/** One row over the board, the list and the timeline. Every choice is in the address. */
export function Filters({
  state,
  address,
  status = false,
  about = true,
  few = false,
}: {
  state: State;
  address: Address;
  status?: boolean;
  about?: boolean;
  /** Only the product and the search, until more are asked for or one of them narrows. */
  few?: boolean;
}) {
  const product = address.query.get("product");
  const detail = dataOf(useQuery<ProductDetail>(product === null ? null : `/products/${encodeURIComponent(product)}`));
  const milestone = Number(address.query.get("milestone"));
  const release = detail?.releases.find((r) => String(r.id) === address.query.get("release"));
  const narrowed = [...FILTERS].some((f) => f !== "product" && address.query.has(f));
  const [more, setMore] = useState(false);
  const all = !few || more || narrowed;
  return (
    <search className="filters unnamed">
      <ProductSelect state={state} address={address} />
      {about && <AboutProduct products={state.products} chosen={product} />}
      <Search address={address} />
      {all && (
        <>
          {status && <OneOf address={address} name="status" label="Status" empty="Any status" words={STATUS} />}
          <OneOf address={address} name="priority" label="Priority" empty="Any priority" words={PRIORITY} />
          <OneOf address={address} name="type" label="Kind" empty="Any kind" words={TYPE} />
          <OneOf address={address} name="assignee" label="Who does it" empty="Anyone" words={WHO} />
          {product !== null && (
            <Select
              label="Milestone"
              items={(detail?.milestones ?? []).map((m) => ({ id: String(m.id), name: m.name }))}
              value={milestone === 0 ? "" : String(milestone)}
              empty="Any milestone"
              onChoose={(id) => go(withQuery(address, { milestone: id }))}
            />
          )}
          {product !== null && (
            <Select
              label="Area"
              items={(detail?.components ?? []).map((a) => ({ id: String(a.id), name: a.name }))}
              value={address.query.get("area") ?? ""}
              empty="Any area"
              onChoose={(id) => go(withQuery(address, { area: id }))}
            />
          )}
          {product !== null && (
            <Select
              label="Version"
              items={[...(detail?.releases ?? [])].map((r) => ({ id: String(r.id), name: r.name }))}
              value={String(release?.id ?? "")}
              empty="Any version"
              onChoose={(id) => go(withQuery(address, { release: id }))}
            />
          )}
          {product !== null && release !== undefined && (
            <Link go={go} href={`/products/${encodeURIComponent(product)}/releases?open=${release.id}`}>
              About {release.name}
            </Link>
          )}
          <Views address={address} />
        </>
      )}
      {few && !narrowed && (
        <Button kind="bare" expanded={more} onPress={() => setMore(!more)}>
          {more ? "Fewer filters" : "More filters"}
        </Button>
      )}
      {address.query.has("label") && (
        <Link go={go} href={withQuery(address, { label: null })} className="button">
          Label {address.query.get("label")}, show all
        </Link>
      )}
      {address.query.has("only") && (
        <Link go={go} href={withQuery(address, { only: null, finished: null })} className="button">
          Finished {day(address.query.get("finished") ?? "")}, show all
        </Link>
      )}
      {narrowed && (
        <Link go={go} href={product === null ? address.path : `${address.path}?product=${encodeURIComponent(product)}`} className="button bare">
          Show all
        </Link>
      )}
      <Link go={go} href={withQuery(address, { ticket: "new" })} className={address.query.has("ticket") ? "button new-ticket" : "button main new-ticket"}>
        New ticket
      </Link>
    </search>
  );
}
