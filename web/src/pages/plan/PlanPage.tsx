import type { PlanDetail, State } from "../../api/shapes.ts";
import { useQuery } from "../../data/cache.ts";
import type { Address } from "../../data/url.ts";
import { Button } from "../../ui/Button.tsx";
import { Link } from "../../ui/Link.tsx";
import { Skeleton, When } from "../../ui/Waiting.tsx";
import { cancelPlan, retryPlan } from "./actions.ts";
import { Draft } from "./Draft.tsx";
import { Interview } from "./Interview.tsx";
import { Said } from "./Said.tsx";
import { Thinking } from "./Thinking.tsx";
import "./plan.css";

function Waiting({ detail, state, words }: { detail: PlanDetail; state: State; words: string }) {
  return (
    <div className="plan-columns">
      <Thinking detail={detail} usual={state.usual} words={words}>
        <Said detail={detail} />
      </Thinking>
    </div>
  );
}

function PlanBody({ detail, state, address }: { detail: PlanDetail; state: State; address: Address }) {
  const { plan, items } = detail;
  const product = state.products.find((p) => p.id === plan.product_id);
  switch (plan.state) {
    case "interview": {
      const waiting = items.some((i) => i.answer === null);
      if (waiting) return <Interview detail={detail} address={address} />;
      return <Waiting detail={detail} state={state} words="Thinking about what you said" />;
    }
    case "planning":
      return <Waiting detail={detail} state={state} words="Writing the plan" />;
    case "ticketing":
      return (
        <div className="stack">
          <Thinking detail={detail} usual={state.usual} words="Splitting the plan into tickets">
            {plan.document !== null && <Draft detail={detail} document={plan.document} products={state.products} address={address} />}
          </Thinking>
        </div>
      );
    case "draft":
      return plan.document === null ? (
        <p>The plan is empty.</p>
      ) : (
        <Draft detail={detail} document={plan.document} products={state.products} address={address} />
      );
    case "approved":
      return (
        <div className="stack">
          {plan.document === null && <h1>{product === undefined ? "This plan is approved" : `${product.name} is being built`}</h1>}
          <p>
            <Link to={product === undefined ? "/board" : `/board?product=${product.key}`} className="button main">
              See its tickets on the board
            </Link>
          </p>
          {plan.document !== null && <Draft detail={detail} document={plan.document} products={state.products} address={address} />}
        </div>
      );
    case "replaced":
      return <h1>This plan was set aside for a newer one.</h1>;
    case "failed":
      return (
        <div className="stack">
          <h1>The plan got stuck</h1>
          <p>{plan.problem ?? "No reason was given."}</p>
          <div className="across">
            <Button kind="main" onPress={() => retryPlan(plan.id)}>
              Try again
            </Button>
            <Button onPress={() => cancelPlan(plan.id)}>Give up on this plan</Button>
          </div>
        </div>
      );
  }
}

export function PlanPage({ id, state, address }: { id: string; state: State; address: Address }) {
  const loaded = useQuery<PlanDetail>(`/plans/${encodeURIComponent(id)}`);
  return (
    <main className="page">
      <When of={loaded} meanwhile={<Skeleton rows={6} height={60} />}>
        {(detail) => <PlanBody detail={detail} state={state} address={address} />}
      </When>
    </main>
  );
}
