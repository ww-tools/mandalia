import { Link } from "../../../vendor/petal/ui";
import type { State } from "../api/shapes.ts";
import type { CopyState } from "../api/types/CopyState.ts";
import type { Leftovers } from "../api/types/Leftovers.ts";
import type { Libraries as Uses } from "../api/types/Libraries.ts";
import type { Numbered } from "../api/types/Numbered.ts";
import type { WatchedProduct } from "../api/types/WatchedProduct.ts";
import { dataOf, useQuery } from "../data/cache.ts";
import { go } from "../data/url.ts";
import { ago, useMinute } from "../words/time.ts";
import { Package } from "./Package.tsx";
import "./libraries.css";

const COPY: Record<CopyState, string> = {
  newest: "Has the newest copy",
  older: "Has an older copy",
  changed: "Its copy was changed or is missing",
  gone: "The library is not on this computer. The copy keeps working",
};

const page = (key: string) => `/products/${encodeURIComponent(key)}/how-it-runs`;

/** What is said of a copy, with the number of the version it holds where there is one. */
function said(words: string, version: string | null): string {
  return version === null ? words : `${words}, ${version}`;
}

/** A package is named by its number, and by how far it is behind and why. */
function Standing({ version, numbered: { behind, why, ticket } }: { version: string | null; numbered: Numbered }) {
  if (behind === 0) return <span className="soft figures">{version}, the newest</span>;
  return (
    <span className="soft figures">
      {version}, {behind} {behind === 1 ? "version" : "versions"} behind
      {why !== null && `: ${why}`}
      {ticket !== null && (
        <>
          {". "}
          <Link go={go} href={`/ticket/${ticket}`}>
            {ticket}
          </Link>
        </>
      )}
    </span>
  );
}

type Held = { copy: CopyState; version: string | null; numbered: Numbered | null };

function Row({ name, to, copy, version, numbered }: { name: string; to: string | null } & Held) {
  return (
    <li>
      {to === null ? (
        <strong>{name}</strong>
      ) : (
        <Link go={go} href={page(to)}>
          <strong>{name}</strong>
        </Link>
      )}
      {numbered !== null ? (
        <Standing version={version} numbered={numbered} />
      ) : (
        <span className={copy === "changed" ? "stuck" : "soft"}>{said(COPY[copy], version)}</span>
      )}
    </li>
  );
}

/** What is said of a package: its number, and the newest where that is known. */
function packaged(version: string, newest: string | null): string {
  if (newest === null) return version;
  return newest === version ? `${version}, the newest` : `${version}. The newest is ${newest}`;
}

/** What it keeps of its own that the library has, and the ticket that removes it. */
function Own({ library, leftovers: { count, failed, ticket } }: { library: string; leftovers: Leftovers }) {
  const words = () => {
    if (failed) return `Could not be looked through for parts that ${library} has`;
    if (count === null) return `Not yet looked through for parts that ${library} has`;
    if (count === 0) return `No parts of its own that ${library} has`;
    return `${count} ${count === 1 ? "part" : "parts"} of its own that ${library} has`;
  };
  return (
    <>
      <span className={failed ? "stuck" : undefined}>{words()}</span>
      {ticket !== null && (
        <>
          {". "}
          <Link go={go} href={`/ticket/${ticket}`}>
            {ticket}
          </Link>
        </>
      )}
    </>
  );
}

/** Every product, on the page of a library that looks for leftovers. */
function Products({ library, products }: { library: string; products: readonly WatchedProduct[] }) {
  const now = useMinute();
  const copy = ({ copy: state, since, version }: WatchedProduct) => {
    if (state === null) return "Does not use it";
    return said(state === "older" && since !== null ? `Has a copy from ${ago(since, now)}` : COPY[state], version);
  };
  return (
    <ul className="ruled watched" aria-label="Products">
      {products.map((p) => (
        <li key={p.key}>
          <div className="libraries-row">
            <Link go={go} href={page(p.key)}>
              <strong>{p.name}</strong>
            </Link>
            {p.numbered !== null ? (
              <Standing version={p.version} numbered={p.numbered} />
            ) : (
              <span className={p.copy === "changed" ? "stuck" : "soft"}>{copy(p)}</span>
            )}
          </div>
          <p>
            <Own library={library} leftovers={p.leftovers} />
          </p>
          {p.exceptions.length > 0 && (
            <>
              <p className="soft small">Kept on purpose:</p>
              <ul className="small soft">
                {[...new Set(p.exceptions)].map((e) => (
                  <li key={e}>{e}</li>
                ))}
              </ul>
            </>
          )}
        </li>
      ))}
    </ul>
  );
}

/** What a product builds in, and, for a library, who builds it in. */
export function Libraries({
  name,
  libraries: { shares, uses, used_by, own, products, package: pack, packages },
  ready,
  onPublish,
}: {
  name: string;
  libraries: Uses;
  /** A copy of it can be sent to GitHub. */
  ready: boolean;
  onPublish: (on: boolean, only?: boolean) => unknown;
}) {
  const library = shares || used_by.length > 0;
  // The products stand here as the person put them on Home.
  const order = dataOf(useQuery<State>("/state"))?.products.map((p) => p.key) ?? [];
  const inOrder = <T extends { key: string }>(list: readonly T[]): T[] => [...list].sort((a, b) => order.indexOf(a.key) - order.indexOf(b.key));
  const builds = uses.length > 0 || packages.length > 0;
  return (
    <>
      {library && (
        <>
          <p>This is a library: other products can build its parts in.</p>
          {pack !== null && <Package pack={pack} ready={ready} onPublish={onPublish} />}
          <h3>{products.length > 0 ? "Products" : "Used by"}</h3>
          {products.length > 0 ? (
            <Products library={name} products={inOrder(products)} />
          ) : used_by.length === 0 ? (
            <p className="soft">No product yet.</p>
          ) : (
            <ul className="ruled libraries" aria-label="Used by">
              {inOrder(used_by).map((u) => (
                <Row key={u.key} name={u.name} to={u.key} copy={u.copy} version={u.version} numbered={u.numbered} />
              ))}
            </ul>
          )}
        </>
      )}
      {library && builds && <h3>It uses</h3>}
      {builds ? (
        <ul className="ruled libraries" aria-label="It uses">
          {uses.map((u) => (
            <Row key={u.slug} name={u.name} to={u.key} copy={u.copy} version={u.version} numbered={u.numbered} />
          ))}
          {packages.map((u) => (
            <li key={`${u.name} ${u.version}`}>
              <a href={u.url} target="_blank" rel="noreferrer">
                <strong>{u.name}</strong>
              </a>
              <span className="soft figures">{packaged(u.version, u.newest)}</span>
            </li>
          ))}
        </ul>
      ) : (
        !library && <p className="soft">It uses none. Ask for a change to add one.</p>
      )}
      {own.map((o) => (
        <p key={o.library}>
          <Own library={o.library} leftovers={o.leftovers} />
        </p>
      ))}
    </>
  );
}

/** Said before a library is removed. */
export function stillUsed(names: readonly string[]): string {
  const all = new Intl.ListFormat("en", { type: "conjunction" }).format(names);
  return `${all} ${names.length === 1 ? "uses" : "use"} it as a library. ${names.length === 1 ? "It keeps its" : "They keep their"} copy and ${names.length === 1 ? "goes" : "go"} on working.`;
}
