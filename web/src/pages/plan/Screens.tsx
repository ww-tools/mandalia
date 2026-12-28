import { Link } from "../../../../vendor/petal/ui";
import { API } from "../../api/client.ts";
import type { Screen } from "../../api/types/Screen.ts";
import { type Address, go, withQuery } from "../../data/url.ts";

/** Drawings of the screens. The frame may run nothing and reach nothing. */
export function Screens({ plan, screens, address }: { plan: number; screens: readonly Screen[]; address: Address }) {
  const shown = screens.find((s) => s.id === address.query.get("screen")) ?? screens[0];
  if (shown === undefined) return null;
  return (
    <section className="screens" aria-label="Screens">
      <nav className="across ways" aria-label="Screens">
        {screens.map((s) => (
          <Link key={s.id} go={go} href={withQuery(address, { screen: s.id })} className="way" aria-current={s === shown ? "page" : undefined}>
            {s.name}
          </Link>
        ))}
      </nav>
      <p>{shown.shows}</p>
      <iframe sandbox="" title={`Drawing of ${shown.name}`} src={`${API}/plans/${plan}/screens/${encodeURIComponent(shown.id)}`} />
    </section>
  );
}
