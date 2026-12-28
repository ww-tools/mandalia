import { Fragment, type ReactNode } from "react";
import type { Ask } from "../api/types/Ask.ts";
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

/** The site an answer opens, said apart from the answers: written by mandalia, not by whoever asked. */
export function Added({ ask }: { ask: Ask }) {
  const option = ask.adds === undefined || ask.adds === null ? undefined : ask.options[ask.adds.option];
  if (ask.adds === undefined || ask.adds === null || option === undefined) return null;
  return (
    <p className="adds">
      Choosing “{option.label}” lets the product reach the site <SiteName name={ask.adds.host} />. What it is for: {ask.adds.purpose}
    </p>
  );
}
