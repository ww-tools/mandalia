import { useState } from "react";
import type { ProductDetail, State } from "../../api/shapes.ts";
import type { Product } from "../../api/types/Product.ts";
import type { Question } from "../../api/types/Question.ts";
import type { Schedule } from "../../api/types/Schedule.ts";
import { attempt, send, useQuery } from "../../data/cache.ts";
import { type Address, go } from "../../data/url.ts";
import { Button } from "../../ui/Button.tsx";
import { Confirm } from "../../ui/Confirm.tsx";
import { EditableText } from "../../ui/EditableText.tsx";
import { QuestionView } from "../../ui/QuestionView.tsx";
import { Radios } from "../../ui/Radios.tsx";
import { Skeleton, When } from "../../ui/Waiting.tsx";
import { ago, until, useMinute } from "../../words/time.ts";
import { ProductSelect } from "../board/Filters.tsx";
import { Milestones, NamedThings } from "./NamedThings.tsx";
import { Section } from "./Section.tsx";

const INTERNET = { no: "It cannot reach the internet", yes: "It may use the internet" } as const;
const PUBLISH = { ask: "Ask me before publishing it", auto: "Publish it by itself" } as const;

function ScheduleRow({ schedule: s }: { schedule: Schedule }) {
  const now = useMinute();
  const [open, setOpen] = useState(false);
  return (
    <li className="schedule">
      <div>
        <p>{s.name}</p>
        <p className="soft small">
          {s.enabled ? (s.next_run_at === null ? "On" : `Next at ${until(s.next_run_at)}`) : "Off"}
          {s.last_run_at !== null && `. Last ran ${ago(s.last_run_at, now)}`}
          {s.last_ok === false && <span className="stuck">, and it did not work</span>}
        </p>
        {open && <pre className="log">{s.last_output}</pre>}
      </div>
      <span className="across">
        {s.last_output !== null && s.last_output !== "" && (
          <Button kind="bare" onPress={() => setOpen(!open)}>
            {open ? "Hide what it said" : "What it said"}
          </Button>
        )}
        <Button label={`Turn ${s.name} ${s.enabled ? "off" : "on"}`} onPress={() => send("PATCH", `/schedules/${s.id}`, { enabled: !s.enabled }, ["state"])}>
          {s.enabled ? "Turn off" : "Turn on"}
        </Button>
      </span>
    </li>
  );
}

function OneProduct({ detail, asked }: { detail: ProductDetail; asked: Question | undefined }) {
  const { product: p } = detail;
  const path = `/products/${p.key}`;
  const save = (change: Partial<Pick<Product, "name" | "internet" | "publish_auto">>) => attempt(send<Product>("PATCH", path, change, ["state"]));
  return (
    <>
      <Section name="Name">
        <EditableText
          single
          className="product-title"
          label="Name of the product"
          value={p.name}
          version={0}
          onSave={async (name) => (await save({ name })) !== null}
        />
      </Section>
      <Section name="Internet">
        <Radios name="May it use the internet?" words={INTERNET} value={p.internet ? "yes" : "no"} onChoose={(v) => void save({ internet: v === "yes" })} />
      </Section>
      <Section name="When a change is finished">
        <Radios
          name="When a change is finished"
          words={PUBLISH}
          value={p.publish_auto ? "auto" : "ask"}
          onChoose={(v) => void save({ publish_auto: v === "auto" })}
        />
        <div className="across">
          <p>
            {p.public_url === null ? (
              "It is only on this computer."
            ) : (
              <>
                Published at{" "}
                <a href={p.public_url} target="_blank" rel="noreferrer">
                  {p.public_url}
                </a>
                {p.kind === "artifact" && ". Only you can open it until you share it in Claude."}
              </>
            )}
          </p>
          <span className="across">
            <Button onPress={() => send("POST", `${path}/publish`, undefined, ["state"])}>{p.public_url === null ? "Publish it" : "Publish it again"}</Button>
            {p.kind === "artifact" && p.public_url !== null && (
              <Button onPress={() => send("POST", `${path}/publish`, { new_page: true }, ["state"])}>Publish as a new page</Button>
            )}
          </span>
        </div>
        {asked !== undefined && <QuestionView question={asked} source={false} />}
      </Section>
      <Section name="Milestones">
        <Milestones productPath={path} milestones={detail.milestones} />
      </Section>
      <Section name="Areas">
        <NamedThings path={`${path}/components`} things={detail.components} what="area" />
      </Section>
      <Section name="Releases">
        <NamedThings path={`${path}/releases`} things={detail.releases} what="release" />
      </Section>
      <Section name="Things it does by the clock">
        {detail.schedules.length === 0 ? (
          <p className="soft">None. Ask for a change to have it do something every day or every week.</p>
        ) : (
          <ul className="ruled">
            {detail.schedules.map((s) => (
              <ScheduleRow key={s.id} schedule={s} />
            ))}
          </ul>
        )}
      </Section>
      <Section name="Remove it">
        <div className="across">
          <p>The product stops and leaves mandalia. Its folder stays on this computer.</p>
          <Confirm
            name="Remove this product"
            sure={`Yes, remove ${p.name}`}
            onYes={async () => {
              await send("DELETE", path, undefined, ["state", "tickets"]);
              go("/settings/products");
            }}
          />
        </div>
      </Section>
    </>
  );
}

function LoadedProduct({ productKey, questions }: { productKey: string; questions: State["questions"] }) {
  const loaded = useQuery<ProductDetail>(`/products/${productKey}`);
  return (
    <When of={loaded} meanwhile={<Skeleton rows={8} height={64} />}>
      {(detail) => (
        <OneProduct detail={detail} asked={questions.find((q) => q.product_id === detail.product.id && (q.kind === "publish" || q.kind === "publish_new"))} />
      )}
    </When>
  );
}

export function ProductSettings({ state, address }: { state: State; address: Address }) {
  const chosen = state.products.find((p) => p.key === address.query.get("product")) ?? state.products[0];
  if (chosen === undefined) return <p className="gone">There are no products yet.</p>;
  const query = new URLSearchParams({ product: chosen.key });
  return (
    <>
      <Section name="Product">
        <div className="narrow">
          <ProductSelect state={state} address={{ path: address.path, query }} all={false} />
        </div>
      </Section>
      <LoadedProduct key={chosen.key} productKey={chosen.key} questions={state.questions} />
    </>
  );
}
