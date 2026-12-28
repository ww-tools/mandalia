import { useState } from "react";
import { Button, Link } from "../../../../vendor/petal/ui";
import type { Usual } from "../../api/shapes.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { send, sends } from "../../data/cache.ts";
import { go } from "../../data/url.ts";
import { openRow } from "../../parts/openRow.ts";
import { ProductMark } from "../../parts/ProductMark.tsx";
import { RunButtons, RunLine } from "../../parts/ProductRun.tsx";
import { TicketWork } from "../../parts/TicketWork.tsx";
import { ago, useMinute } from "../../words/time.ts";
import { count, noFitThere, versionLabel } from "../../words/words.ts";

function Actions({ product: p, onAsk }: { product: ProductCard; onAsk: () => void }) {
  const planning = p.plan_id !== null;
  return (
    <div className="product-actions">
      <RunButtons product={p} />
      {planning ? (
        <Link go={go} href={`/plan/${p.plan_id}`} className="button">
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
    const made = await send<{ id: number }>("POST", `/products/${product.key}/plans`, { request }, ["state", "plan"]);
    go(`/plan/${made.id}`);
  };
  return (
    <form className="ask-row change-form" onSubmit={sends(ask)}>
      <input /* petal: Field has no placeholder, and cannot take the focus as it appears */
        className="field"
        autoFocus
        aria-label={`What should change in ${product.name}?`}
        placeholder={`What should change in ${product.name}?`}
        value={request}
        onChange={(event) => setRequest(event.target.value)}
      />
      <Button submit>Ask for this change</Button>
      <Button kind="bare" onPress={onClose}>
        Close
      </Button>
    </form>
  );
}

export function ProductRow({ product: p, work, usual }: { product: ProductCard; work: readonly Ticket[]; usual: Usual }) {
  const [asking, setAsking] = useState(false);
  const now = useMinute();
  const isNew = p.run_state === "new" && p.plan_id !== null;
  const to = `/products/${p.key}`;
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the name inside is the same link for the keyboard
    <li className="product" onClick={openRow(to)}>
      <div className="product-row">
        <div className="product-name">
          <h3>
            <ProductMark of={p.key} />
            <Link go={go} href={to}>
              {p.name}
            </Link>
            {p.version !== null && <span className="product-version soft figures"> {versionLabel(p.version, p.later)}</span>}
          </h3>
          <RunLine product={p} />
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
