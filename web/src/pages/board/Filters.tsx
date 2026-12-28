import { useEffect, useRef, useState } from "react";
import type { ProductDetail, State } from "../../api/shapes.ts";
import type { SavedView } from "../../api/types/SavedView.ts";
import { attempt, dataOf, send, useQuery } from "../../data/cache.ts";
import { FILTERS } from "../../data/tickets.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { AboutProduct } from "../../ui/AboutProduct.tsx";
import { Link } from "../../ui/Link.tsx";
import { NamedSelect, Select } from "../../ui/Select.tsx";
import { SelectBox } from "../../ui/SelectBox.tsx";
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
    <input type="search" className="field search" aria-label="Search" placeholder="Search" value={words} onChange={(event) => setWords(event.target.value)} />
  );
}

function OneOf<K extends string>({ address, name, label, empty, words }: { address: Address; name: string; label: string; empty: string; words: Words<K> }) {
  const value = address.query.get(name) ?? "";
  return (
    <Select
      label={label}
      words={words}
      value={isKey(words, value) ? value : ""}
      empty={empty}
      onChoose={(v) => go(withQuery(address, { [name]: v }))}
      onClear={() => go(withQuery(address, { [name]: null }))}
    />
  );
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
        onSubmit={(event) => {
          event.preventDefault();
          void attempt(send("POST", "/views", { name, query }, ["state"])).then((saved) => saved !== null && setNaming(false));
        }}>
        <input
          className="field view-name"
          autoFocus
          aria-label="Name of this view"
          placeholder="Name of this view"
          value={name}
          onChange={(event) => setName(event.target.value)}
        />
        <button type="submit" className="button">
          Keep view
        </button>
      </form>
    );
  const pick = (chosen: string): void => {
    const view = views.find((v) => String(v.id) === chosen);
    if (chosen === "keep") setNaming(true);
    else if (chosen === "drop" && current !== undefined) void attempt(send("DELETE", `/views/${current.id}`, undefined, ["state"]));
    else go(view === undefined ? address.path : `${address.path}?${view.query}`);
  };
  return (
    <SelectBox label="Saved views" value={current?.id ?? ""} quiet={false} onPick={pick}>
      <option value="">Saved views</option>
      {views.map((v) => (
        <option key={v.id} value={v.id}>
          {v.name}
        </option>
      ))}
      {current === undefined && query !== "" && <option value="keep">Keep this view…</option>}
      {current !== undefined && <option value="drop">Forget “{current.name}”</option>}
    </SelectBox>
  );
}

export function ProductSelect({ state, address, all = true }: { state: State; address: Address; all?: boolean }) {
  const key = address.query.get("product") ?? "";
  return (
    <SelectBox label="Product" value={key} quiet={false} onPick={(chosen) => go(withQuery(address, { product: chosen, milestone: null, ticket: null }))}>
      {all && <option value="">All products</option>}
      {state.products.map((p) => (
        <option key={p.id} value={p.key}>
          {p.name}
        </option>
      ))}
    </SelectBox>
  );
}

/** One row over the board, the list and the timeline. Every choice is in the address. */
export function Filters({ state, address, status = false, about = true }: { state: State; address: Address; status?: boolean; about?: boolean }) {
  const product = address.query.get("product");
  const detail = dataOf(useQuery<ProductDetail>(product === null ? null : `/products/${encodeURIComponent(product)}`));
  const milestone = Number(address.query.get("milestone"));
  const narrowed = [...FILTERS].some((f) => f !== "product" && address.query.has(f));
  return (
    <search className="filters">
      <ProductSelect state={state} address={address} />
      {about && <AboutProduct products={state.products} chosen={product} />}
      <Search address={address} />
      {status && <OneOf address={address} name="status" label="Status" empty="Any status" words={STATUS} />}
      <OneOf address={address} name="priority" label="Priority" empty="Any priority" words={PRIORITY} />
      <OneOf address={address} name="type" label="Kind" empty="Any kind" words={TYPE} />
      <OneOf address={address} name="assignee" label="Who does it" empty="Anyone" words={WHO} />
      {product !== null && (
        <NamedSelect
          label="Milestone"
          options={detail?.milestones ?? []}
          value={milestone === 0 ? null : milestone}
          empty="Any milestone"
          onChoose={(id) => go(withQuery(address, { milestone: id === null ? null : String(id) }))}
        />
      )}
      <Views address={address} />
      {address.query.has("label") && (
        <Link to={withQuery(address, { label: null })} className="button">
          Label {address.query.get("label")}, show all
        </Link>
      )}
      {narrowed && (
        <Link to={product === null ? address.path : `${address.path}?product=${encodeURIComponent(product)}`} className="button bare">
          Show all
        </Link>
      )}
      <Link to={withQuery(address, { ticket: "new" })} className={address.query.has("ticket") ? "button new-ticket" : "button main new-ticket"}>
        New ticket
      </Link>
    </search>
  );
}
