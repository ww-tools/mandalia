import type { State } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { Turns } from "../../app/Turns.tsx";
import { dataOf, useQuery } from "../../data/cache.ts";
import { HoursWait } from "../../parts/HoursWait.tsx";
import { AskBox } from "./AskBox.tsx";
import { NeedsYou } from "./NeedsYou.tsx";
import { ProductList } from "./ProductList.tsx";
import { ToTry } from "./ToTry.tsx";
import "./home.css";

export function HomePage({ state }: { state: State }) {
  const underWay = dataOf(useQuery<Ticket[]>("/tickets?status=in_progress,in_review")) ?? [];
  return (
    <main>
      <AskBox name={state.settings.person_name} />
      <HoursWait state={state} />
      {state.questions.length > 0 && <NeedsYou questions={state.questions} />}
      {state.to_try.length > 0 && <ToTry milestones={state.to_try} products={state.products} />}
      <section className="page">
        <div className="head">
          <h2>Your products</h2>
        </div>
        <Turns state={state} />
        {state.products.length === 0 ? (
          <p className="gone">Nothing here yet.</p>
        ) : (
          <ProductList products={state.products} usual={state.usual} underWay={underWay} />
        )}
      </section>
    </main>
  );
}
