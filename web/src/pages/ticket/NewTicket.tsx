import { useState } from "react";
import { Button, Field, Select } from "../../../../vendor/petal/ui";
import type { State, TicketDraft } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { send, sends } from "../../data/cache.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { focusFirst } from "../../parts/focusFirst.ts";
import { only, PRIORITY, SIZE, TYPE, WHO } from "../../words/words.ts";

export function NewTicket({ state, address }: { state: State; address: Address }) {
  const ready = state.products.filter((p) => p.run_state !== "new" || p.plan_id === null);
  const [draft, setDraft] = useState<TicketDraft>({
    product: address.query.get("product") ?? ready[0]?.key ?? "",
    title: "",
    body: "",
    type: "task",
    priority: "medium",
    assignee: "claude",
    status: "todo",
  });
  const change = (part: Partial<TicketDraft>): void => setDraft({ ...draft, ...part });
  const add = async (): Promise<void> => {
    const made = await send<Ticket>("POST", "/tickets", draft, ["tickets"]);
    go(withQuery(address, { ticket: made.key }), "replace");
  };
  return (
    <form className="stack new-form" ref={focusFirst} onSubmit={sends(add)}>
      <Field label="What should be done?" value={draft.title} onChange={(title) => change({ title })} />
      <Field long label="Anything Claude should know" value={draft.body ?? ""} onChange={(body) => change({ body })} />
      <div className="pairs">
        <Select label="Product" items={ready.map((p) => ({ id: p.key, name: p.name }))} value={draft.product} onChoose={(product) => change({ product })} />
        <Select
          label="When"
          words={{ todo: "As soon as it can", backlog: "Later, set it aside in the backlog" }}
          value={draft.status === "backlog" ? "backlog" : "todo"}
          onChoose={(status) => change({ status })}
        />
        <Select label="Kind" words={only(TYPE, ["task", "story", "bug", "epic"])} value={draft.type ?? "task"} onChoose={(type) => change({ type })} />
        <Select label="Priority" words={PRIORITY} value={draft.priority ?? "medium"} onChoose={(priority) => change({ priority })} />
        <Select label="Who does it" words={WHO} value={draft.assignee ?? "claude"} onChoose={(assignee) => change({ assignee })} />
        <Select
          label="Size"
          words={SIZE}
          value={draft.estimate === undefined ? "" : (String(draft.estimate) as keyof typeof SIZE)}
          empty="Not said"
          onChoose={(points) => change({ estimate: Number(points) })}
        />
      </div>
      <p>
        <Button submit kind="main">
          Add ticket
        </Button>
      </p>
    </form>
  );
}
