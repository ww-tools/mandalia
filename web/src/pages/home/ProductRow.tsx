import { useState } from "react";
import type { Usual } from "../../api/shapes.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { attempt, send } from "../../data/cache.ts";
import { say } from "../../data/notice.ts";
import { go } from "../../data/url.ts";
import { Button } from "../../ui/Button.tsx";
import { Form } from "../../ui/Form.tsx";
import { Link } from "../../ui/Link.tsx";
import { openRow } from "../../ui/openRow.ts";
import { TicketWork } from "../../ui/TicketWork.tsx";
import { ago, useMinute } from "../../words/time.ts";
import { count, noFitThere, runSentence, versionLabel, whoUses } from "../../words/words.ts";

export function addressOf(slug: string): string {
  return `http://${slug}.localhost:${location.port}`;
}

function State({ product: p }: { product: ProductCard }) {
  if (p.run_state === "running")
    return (
      <p>
        <span className="good">Running</span>{" "}
        <a href={addressOf(p.slug)} target="_blank" rel="noreferrer" className="soft">
          {addressOf(p.slug).slice("http://".length)}
        </a>
      </p>
    );
  return <p className={p.run_state === "broken" || p.plan_state === "failed" ? "stuck" : "soft"}>{runSentence(p)}</p>;
}

function Actions({ product: p, onAsk }: { product: ProductCard; onAsk: () => void }) {
  const start = () => send("POST", `/products/${p.key}/start`, undefined, ["state"]);
  const stop = async (): Promise<void> => {
    const { used_by } = await send<{ used_by: string[] }>("POST", `/products/${p.key}/stop`, undefined, ["state"]);
    if (used_by.length > 0) say(`${whoUses(used_by, p.name)} and cannot reach it until ${p.name} is started again.`);
  };
  const planning = p.plan_id !== null;
  return (
    <div className="product-actions">
      {p.run_state === "running" && (
        <a className="button" href={addressOf(p.slug)} target="_blank" rel="noreferrer">
          Open
        </a>
      )}
      {p.run_state === "running" && <Button onPress={stop}>Stop</Button>}
      {(p.run_state === "stopped" || p.run_state === "broken") && <Button onPress={start}>Start</Button>}
      {planning ? (
        <Link to={`/plan/${p.plan_id}`} className="button">
          {p.plan_state === "draft" ? "Read the plan" : "See the plan"}
        </Link>
      ) : (
        <Button onPress={onAsk}>Ask for a change</Button>
      )}
    </div>
  );
}

function ChangeForm({ product, onClose }: { product: ProductCard; onClose: () => void }) {
  const [request, setRequest] = useState("");
  const ask = async (): Promise<void> => {
    const made = await attempt(send<{ id: number }>("POST", `/products/${product.key}/plans`, { request }, ["state", "plan"]));
    if (made !== null) go(`/plan/${made.id}`);
  };
  return (
    <Form className="ask-row change-form" onSend={ask}>
      <input
        className="field"
        autoFocus
        aria-label={`What should change in ${product.name}?`}
        placeholder={`What should change in ${product.name}?`}
        value={request}
        onChange={(event) => setRequest(event.target.value)}
      />
      <button type="submit" className="button">
        Ask for this change
      </button>
      <Button kind="bare" onPress={onClose}>
        Close
      </Button>
    </Form>
  );
}

export function ProductRow({ product: p, work, usual }: { product: ProductCard; work: readonly Ticket[]; usual: Usual }) {
  const [asking, setAsking] = useState(false);
  const now = useMinute();
  const isNew = p.run_state === "new" && p.plan_id !== null;
  const to = isNew ? `/plan/${p.plan_id}` : `/board?product=${p.key}`;
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the name inside is the same link for the keyboard
    <li className="product" onClick={openRow(to)}>
      <div className="product-row">
        <div className="product-name">
          <h3>
            <Link to={to}>{p.name}</Link>
            {p.version !== null && <span className="product-version soft figures"> {versionLabel(p.version, p.later)}</span>}
          </h3>
          <State product={p} />
          {!isNew && p.plan_state !== null && (
            <p className="needs">{p.plan_state === "draft" ? "A change is ready for you to read" : "A change is being planned"}</p>
          )}
        </div>
        <div className="product-work">
          {!isNew && <p className="figures">{p.open === 0 ? `All ${p.done} tickets are finished` : `${count(p.open, "ticket")} open, ${p.done} finished`}</p>}
          {isNew && <p className="soft">{p.idea}</p>}
          {work.map((t) => (
            <TicketWork key={t.id} ticket={t} usual={usual} named />
          ))}
          {p.folder_note !== null && <p className="stuck">{p.folder_note}</p>}
          {p.github && noFitThere(p.github_note) && <p className="stuck">{p.github_note}</p>}
        </div>
        <div className="soft product-when figures">
          <p>Changed {ago(p.updated_at, now)}</p>
          {p.github_url !== null && (
            <p>
              <a href={p.github_url} target="_blank" rel="noreferrer" aria-label={`${p.name} on GitHub`}>
                GitHub
              </a>
            </p>
          )}
        </div>
        <Actions product={p} onAsk={() => setAsking(true)} />
      </div>
      {asking && <ChangeForm product={p} onClose={() => setAsking(false)} />}
    </li>
  );
}
