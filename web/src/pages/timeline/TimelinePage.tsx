import { Link, When } from "../../../../vendor/petal/ui";
import type { ProductDetail, State } from "../../api/shapes.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { Under } from "../../app/under.tsx";
import { fetched, useQuery, useSteadyQuery } from "../../data/cache.ts";
import { ticketsPath } from "../../data/tickets.ts";
import type { Address } from "../../data/url.ts";
import { go } from "../../data/url.ts";
import { useMinute } from "../../words/time.ts";
import { Filters } from "../board/Filters.tsx";
import { TicketPanel } from "../ticket/TicketPanel.tsx";
import { Chart } from "./Chart.tsx";
import { rowsOf } from "./rows.ts";
import "./timeline.css";

function ProductTimeline({ product, tickets, address }: { product: ProductCard; tickets: readonly Ticket[]; address: Address }) {
  const loaded = useQuery<ProductDetail>(`/products/${product.key}`);
  const now = useMinute();
  const wanted = Number(address.query.get("milestone"));
  return (
    <section className="timeline" aria-label={product.name}>
      <div className="head">
        <h2>
          <Link go={go} href={`/products/${product.key}`}>
            {product.name}
          </Link>
        </h2>
        <Link go={go} href={`/products/${product.key}/milestones`} className="small">
          Change the milestones
        </Link>
      </div>
      <When {...fetched(loaded)} rows={tickets.length + 1} height={44}>
        {(detail) => (
          <Chart
            rows={rowsOf(
              detail.milestones.filter((m) => wanted === 0 || m.id === wanted),
              tickets,
              now,
            )}
            now={now}
            address={address}
            product={product.key}
            releases={detail.releases}
          />
        )}
      </When>
    </section>
  );
}

export function TimelinePage({ state, address }: { state: State; address: Address }) {
  const loaded = useSteadyQuery<Ticket[]>(ticketsPath(address.query));
  return (
    <main className="with-panel">
      <div className="page">
        <h1 className="unseen">Timeline</h1>
        <Under>
          <Filters state={state} address={address} about={false} />
        </Under>
        <When {...fetched(loaded)} rows={14} height={36}>
          {(tickets) => {
            const shown = state.products.filter((p) => tickets.some((t) => t.product_id === p.id));
            if (shown.length === 0) return <p className="gone">No tickets to show.</p>;
            return shown.map((p) => <ProductTimeline key={p.id} product={p} tickets={tickets.filter((t) => t.product_id === p.id)} address={address} />);
          }}
        </When>
      </div>
      <TicketPanel state={state} address={address} />
    </main>
  );
}
