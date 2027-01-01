import { Button, Link } from "petal";
import type { MilestoneRow } from "../../api/types/MilestoneRow.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import { send } from "../../data/cache.ts";
import { go } from "../../data/url.ts";
import { RunButtons, RunLine } from "../../parts/ProductRun.tsx";

/** Finished milestones, each until the person says they tried it. */
export function ToTry({ milestones, products }: { milestones: readonly MilestoneRow[]; products: readonly ProductCard[] }) {
  return (
    <section className="page" aria-labelledby="to-try">
      <div className="head">
        <h2 id="to-try">Ready for you to try</h2>
      </div>
      <ul className="ruled">
        {milestones.map((m) => {
          const p = products.find((x) => x.id === m.product_id);
          return (
            p && (
              <li key={m.id} className="to-try">
                <div>
                  <h3>
                    “{m.name}” is finished in{" "}
                    <Link go={go} href={`/products/${p.key}`}>
                      {p.name}
                    </Link>
                  </h3>
                  <p>{m.try_it || "Open it and see that it does what you wanted."}</p>
                  <RunLine product={p} />
                </div>
                <div className="product-actions">
                  {!p.itself && <RunButtons product={p} noStop />}
                  <Button onPress={() => send("PATCH", `/milestones/${m.id}`, { tried: true }, ["state"])}>I tried it</Button>
                </div>
              </li>
            )
          );
        })}
      </ul>
    </section>
  );
}
