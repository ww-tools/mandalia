import { Fragment, type ReactNode } from "react";
import type { Source } from "../api/types/Source.ts";
import "./sites.css";

/** A site's name, whole. A long one wraps, at its dots where it can. */
export function SiteName({ name }: { name: string }) {
  return (
    <strong className="site-name">
      {name.split(".").map((part, i) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one name never move.
        <Fragment key={i}>
          {i > 0 && (
            <>
              .<wbr />
            </>
          )}
          {part}
        </Fragment>
      ))}
    </strong>
  );
}

/** Outside sites, each with what it is for, and what can be done with it. */
export function Sites({ sites, action }: { sites: readonly Source[]; action?: (site: Source) => ReactNode }) {
  return (
    <ul className="ruled sites">
      {sites.map((site) => (
        <li key={site.host}>
          <div>
            <p>
              <SiteName name={site.host} />
            </p>
            <p>{site.purpose}</p>
          </div>
          {action?.(site)}
        </li>
      ))}
    </ul>
  );
}
