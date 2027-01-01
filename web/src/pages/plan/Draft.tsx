import { Button, Field } from "petal";
import { useState } from "react";
import type { PlanDetail } from "../../api/shapes.ts";
import type { Plan } from "../../api/types/Plan.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import { sends } from "../../data/cache.ts";
import type { Address } from "../../data/url.ts";
import { focusFirst } from "../../parts/focusFirst.ts";
import { Sites } from "../../parts/Sites.tsx";
import { approvePlan, askForChange } from "./actions.ts";
import { Screens } from "./Screens.tsx";

function Items({ name, items }: { name: string; items: readonly string[] }) {
  if (items.length === 0) return null;
  return (
    <section>
      <h2>{name}</h2>
      <ul className="ruled plain-list">
        {items.map((item) => (
          <li key={item}>{item}</li>
        ))}
      </ul>
    </section>
  );
}

function Outside({ sites, draft }: { sites: Plan["sources"]; draft: boolean }) {
  if (sites.length === 0) return null;
  return (
    <section>
      <h2>Outside sites it uses</h2>
      <p className="outside-note">
        It uses the internet. {draft ? "Approving lets it reach these sites" : "It may reach these sites"}, and names below them, such as www in front of a
        name.
      </p>
      <Sites sites={sites} keys />
      {sites.some((s) => s.key) && <p className="outside-note">You enter keys in the product’s settings, once it is built.</p>}
    </section>
  );
}

function ChangePlan({ plan, onClose }: { plan: number; onClose: () => void }) {
  const [note, setNote] = useState("");
  const submit = async (): Promise<void> => {
    await askForChange(plan, note);
  };
  return (
    <form className="stack" ref={focusFirst} onSubmit={sends(submit)}>
      <Field long label="What should be different?" value={note} onChange={setNote} />
      <div className="across">
        <Button submit kind="main">
          Send the change
        </Button>
        <Button kind="bare" onPress={onClose}>
          Close
        </Button>
      </div>
    </form>
  );
}

function Decide({ plan }: { plan: number }) {
  const [changing, setChanging] = useState(false);
  if (changing) return <ChangePlan plan={plan} onClose={() => setChanging(false)} />;
  return (
    <div className="across">
      <Button kind="main" onPress={() => approvePlan(plan)}>
        Approve and start building
      </Button>
      <Button onPress={() => setChanging(true)}>Change something</Button>
    </div>
  );
}

interface Props {
  detail: PlanDetail;
  document: Plan;
  products: readonly ProductCard[];
  address: Address;
}

/** The plan in plain words, with pictures of its screens. */
export function Draft({ detail, document: p, products, address }: Props) {
  const { plan, screens } = detail;
  const drawn = p.screens.filter((s) => screens.includes(s.id));
  const used = p.uses.map((slug) => products.find((x) => x.slug === slug || x.old_slugs.includes(slug))?.name ?? slug);
  return (
    <div className="draft">
      <div className="draft-words">
        <div className="stack">
          <h1>{p.name}</h1>
          <p className="purpose">{p.purpose}</p>
          <p>For {p.audience.charAt(0).toLowerCase() + p.audience.slice(1)}</p>
          {plan.state === "draft" && <Decide plan={plan.id} />}
        </div>
        <Items name="What it is built with" items={p.tools !== "web" && p.technology ? [p.technology] : []} />
        <Outside sites={p.sources} draft={plan.state === "draft"} />
        <Items name="What it does" items={p.features} />
        <Items name="What it leaves out" items={p.left_out} />
        <section>
          <h2>In this order</h2>
          <ol className="ruled plain-list">
            {p.milestones.map((m) => (
              <li key={m.name}>
                <strong>{m.name}</strong>
                <p>{m.try_it}</p>
              </li>
            ))}
          </ol>
        </section>
        <Items
          name="What it keeps, and where"
          items={[p.saves, p.internet || p.sources.length > 0 ? "It uses the internet." : "It works without the internet."]}
        />
        <Items name="Other products it uses" items={used} />
        <Items name="What was assumed" items={p.assumptions} />
      </div>
      {drawn.length > 0 && <Screens plan={plan.id} screens={drawn} address={address} />}
    </div>
  );
}
