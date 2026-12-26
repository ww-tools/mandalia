import { useState } from "react";
import { call } from "../../api/client.ts";
import type { State } from "../../api/shapes.ts";
import type { Product } from "../../api/types/Product.ts";
import { attempt, send } from "../../data/cache.ts";
import { go } from "../../data/url.ts";
import { Busy } from "../../ui/Busy.tsx";
import { Form } from "../../ui/Form.tsx";

/** The new product's plan is found through the state, because making a product answers with the product only. */
async function planOf(product: Product): Promise<string> {
  const state = await call<State>("GET", "/state");
  const plan = state.products.find((p) => p.id === product.id)?.plan_id ?? null;
  return plan === null ? "/" : `/plan/${plan}`;
}

export function AskBox({ name }: { name: string }) {
  const [idea, setIdea] = useState("");
  const [busy, setBusy] = useState(false);
  const ask = async (): Promise<void> => {
    if (busy) return;
    setBusy(true);
    const product = await attempt(send<Product>("POST", "/products", { idea }, ["state"]).then(planOf));
    setBusy(false);
    if (product !== null) go(product);
  };
  return (
    <Form className="page ask-box" onSend={ask}>
      <h1>
        <label htmlFor="idea">{name === "" ? "What do you want to make?" : `What do you want to make, ${name}?`}</label>
      </h1>
      <div className="ask-row">
        <input
          id="idea"
          className="field"
          value={idea}
          onChange={(event) => setIdea(event.target.value)}
          placeholder="A page where my book club votes on the next book"
          autoComplete="off"
        />
        <button type="submit" className="button main" aria-busy={busy}>
          {busy ? <Busy>Start with this idea</Busy> : "Start with this idea"}
        </button>
      </div>
    </Form>
  );
}
