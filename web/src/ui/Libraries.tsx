import type { CopyState } from "../api/types/CopyState.ts";
import type { Libraries as Uses } from "../api/types/Libraries.ts";
import { Link } from "./Link.tsx";
import "./libraries.css";

const COPY: Record<CopyState, string> = {
  newest: "Has the newest copy",
  older: "Has an older copy",
  changed: "Its copy was changed or is missing",
  gone: "The library is not on this computer. The copy keeps working",
};

const page = (key: string) => `/settings/products?product=${encodeURIComponent(key)}`;

function Row({ name, to, copy }: { name: string; to: string | null; copy: CopyState }) {
  return (
    <li>
      {to === null ? (
        <strong>{name}</strong>
      ) : (
        <Link to={page(to)}>
          <strong>{name}</strong>
        </Link>
      )}
      <span className={copy === "changed" ? "stuck" : "soft"}>{COPY[copy]}</span>
    </li>
  );
}

/** What a product builds in, and, for a library, who builds it in. */
export function Libraries({ libraries: { shares, uses, used_by } }: { libraries: Uses }) {
  const library = shares || used_by.length > 0;
  return (
    <>
      {library && (
        <>
          <p>This is a library: other products can build its parts in.</p>
          <h3>Used by</h3>
          {used_by.length === 0 ? (
            <p className="soft">No product yet.</p>
          ) : (
            <ul className="ruled libraries" aria-label="Used by">
              {used_by.map((u) => (
                <Row key={u.key} name={u.name} to={u.key} copy={u.copy} />
              ))}
            </ul>
          )}
        </>
      )}
      {library && uses.length > 0 && <h3>It uses</h3>}
      {uses.length > 0 ? (
        <ul className="ruled libraries" aria-label="It uses">
          {uses.map((u) => (
            <Row key={u.slug} name={u.name} to={u.key} copy={u.copy} />
          ))}
        </ul>
      ) : (
        !library && <p className="soft">It uses none. Ask for a change to add one.</p>
      )}
    </>
  );
}

/** Said before a library is removed. */
export function stillUsed(names: readonly string[]): string {
  const all = new Intl.ListFormat("en", { type: "conjunction" }).format(names);
  return `${all} ${names.length === 1 ? "uses" : "use"} it as a library. ${names.length === 1 ? "It keeps its" : "They keep their"} copy and ${names.length === 1 ? "goes" : "go"} on working.`;
}
