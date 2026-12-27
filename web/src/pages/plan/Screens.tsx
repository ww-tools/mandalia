import { API } from "../../api/client.ts";
import type { Screen } from "../../api/types/Screen.ts";
import { type Address, withQuery } from "../../data/url.ts";
import { Link } from "../../ui/Link.tsx";

/** Drawings of the screens. The frame may run nothing and reach nothing. */
export function Screens({ plan, screens, address }: { plan: number; screens: readonly Screen[]; address: Address }) {
  const shown = screens.find((s) => s.id === address.query.get("screen")) ?? screens[0];
  if (shown === undefined) return null;
  return (
    <section className="screens" aria-label="Screens">
      <nav className="across tabs" aria-label="Screens">
        {screens.map((s) => (
          <Link key={s.id} to={withQuery(address, { screen: s.id })} className="tab" current={s === shown}>
            {s.name}
          </Link>
        ))}
      </nav>
      <p>{shown.shows}</p>
      <iframe sandbox="" title={`Drawing of ${shown.name}`} src={`${API}/plans/${plan}/screens/${encodeURIComponent(shown.id)}`} />
    </section>
  );
}
