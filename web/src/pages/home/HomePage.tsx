import type { State } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { dataOf, useQuery } from "../../data/cache.ts";
import { AskBox } from "./AskBox.tsx";
import { NeedsYou } from "./NeedsYou.tsx";
import { ProductRow } from "./ProductRow.tsx";
import "./home.css";

export function HomePage({ state }: { state: State }) {
  const underWay = dataOf(useQuery<Ticket[]>("/tickets?status=in_progress,in_review")) ?? [];
  return (
    <main>
      <AskBox name={state.settings.person_name} />
      {state.questions.length > 0 && <NeedsYou questions={state.questions} />}
      <section className="page">
        <div className="head">
          <h2>Your products</h2>
        </div>
        {state.products.length === 0 ? (
          <p className="gone">Nothing here yet. Say above what you want to make, in your own words, and mandalia asks about the rest.</p>
        ) : (
          <ul className="ruled">
            {state.products.map((p) => (
              <ProductRow key={p.id} product={p} usual={state.usual} work={underWay.filter((t) => t.product_id === p.id && t.working_on !== null)} />
            ))}
          </ul>
        )}
      </section>
    </main>
  );
}
