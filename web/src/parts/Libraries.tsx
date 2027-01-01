import { Link } from "petal";
import type { State } from "../api/shapes.ts";
import type { CopyState } from "../api/types/CopyState.ts";
import type { Leftovers } from "../api/types/Leftovers.ts";
import type { Libraries as Uses } from "../api/types/Libraries.ts";
import type { Numbered } from "../api/types/Numbered.ts";
import type { Product } from "../api/types/Product.ts";
import type { WatchedProduct } from "../api/types/WatchedProduct.ts";
import { dataOf, useQuery } from "../data/cache.ts";
import { go } from "../data/url.ts";
import { Package } from "./Package.tsx";
import "./libraries.css";

const page = (key: string) => `/products/${encodeURIComponent(key)}/how-it-runs`;

/** What is said of a library a product has no package of. */
const copied = (state: CopyState) =>
  state === "gone" ? "The library is not on this computer. The copy keeps working" : "Has a copy of it, which gets no newer versions";

/** A version in words, why it is behind, and the ticket that says more. */
function Standing({ said, why, ticket }: { said: string; why: string | null; ticket: string | null }) {
  return (
    <span className="soft figures">
      {said}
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

const counted = (version: string | null, behind: number) => `${version}, ${behind === 0 ? "the newest" : `${behind} version${behind === 1 ? "" : "s"} behind`}`;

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
      {numbered !== null ? <Standing said={counted(version, numbered.behind)} {...numbered} /> : <span className="soft">{copied(copy)}</span>}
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
  return (
    <ul className="ruled watched" aria-label="Products">
      {products.map((p) => (
        <li key={p.key}>
          <div className="libraries-row">
            <Link go={go} href={page(p.key)}>
              <strong>{p.name}</strong>
            </Link>
            {p.numbered !== null ? (
              <Standing said={counted(p.version, p.numbered.behind)} {...p.numbered} />
            ) : (
              <span className="soft">{p.copy === null ? "Does not use it" : copied(p.copy)}</span>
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
  repository,
  libraries: { shares, uses, used_by, own, products, package: pack, packages },
  ready,
  onPublish,
  onFine,
}: {
  name: string;
  repository: Pick<Product, "github_public" | "github_url">;
  libraries: Uses;
  /** A copy of it can be sent to GitHub. */
  ready: boolean;
  onPublish: (on: boolean, only?: boolean) => unknown;
  onFine: (ids: string[]) => unknown;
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
          {pack !== null && <Package pack={pack} repository={repository} ready={ready} onPublish={onPublish} onFine={onFine} />}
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
              <Standing said={packaged(u.version, u.newest)} why={u.why} ticket={u.ticket} />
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
  return `${all} ${names.length === 1 ? "uses" : "use"} it as a library. ${names.length === 1 ? "It keeps the version it has and goes" : "They keep the version they have and go"} on working.`;
}
