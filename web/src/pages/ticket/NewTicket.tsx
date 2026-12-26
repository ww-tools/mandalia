import { useState } from "react";
import type { State, TicketDraft } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { attempt, send } from "../../data/cache.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { Form } from "../../ui/Form.tsx";
import { Labeled } from "../../ui/Labeled.tsx";
import { Select } from "../../ui/Select.tsx";
import { SelectBox } from "../../ui/SelectBox.tsx";
import { PRIORITY, SIZE, STATUS, TYPE, WHO } from "../../words/words.ts";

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
    const made = await attempt(send<Ticket>("POST", "/tickets", draft, ["tickets"]));
    if (made !== null) go(withQuery(address, { ticket: made.key }), "replace");
  };
  return (
    <Form className="stack new-form" onSend={add}>
      <Labeled name="What should be done?">
        <input className="field" autoFocus aria-label="Title" value={draft.title} onChange={(event) => change({ title: event.target.value })} />
      </Labeled>
      <Labeled name="Anything Claude should know">
        <textarea className="field" aria-label="Description" value={draft.body} onChange={(event) => change({ body: event.target.value })} />
      </Labeled>
      <div className="pairs">
        <Labeled name="Product">
          <SelectBox label="Product" quiet={false} value={draft.product} onPick={(product) => change({ product })}>
            {ready.map((p) => (
              <option key={p.id} value={p.key}>
                {p.name}
              </option>
            ))}
          </SelectBox>
        </Labeled>
        <Labeled name="When">
          <Select
            label="When"
            words={{ ...STATUS, todo: "As soon as it can", backlog: "Later, set it aside in the backlog" }}
            only={["todo", "backlog"]}
            value={draft.status ?? "todo"}
            onChoose={(status) => change({ status })}
          />
        </Labeled>
        <Labeled name="Kind">
          <Select label="Kind" words={TYPE} only={["task", "story", "bug", "epic"]} value={draft.type ?? "task"} onChoose={(type) => change({ type })} />
        </Labeled>
        <Labeled name="Priority">
          <Select label="Priority" words={PRIORITY} value={draft.priority ?? "medium"} onChoose={(priority) => change({ priority })} />
        </Labeled>
        <Labeled name="Who does it">
          <Select label="Who does it" words={WHO} value={draft.assignee ?? "claude"} onChoose={(assignee) => change({ assignee })} />
        </Labeled>
        <Labeled name="Size">
          <Select
            label="Size"
            words={SIZE}
            value={draft.estimate === undefined ? "" : (String(draft.estimate) as keyof typeof SIZE)}
            empty="Not said"
            onChoose={(points) => change({ estimate: Number(points) })}
          />
        </Labeled>
      </div>
      <p>
        <button type="submit" className="button main">
          Add ticket
        </button>
      </p>
    </Form>
  );
}
