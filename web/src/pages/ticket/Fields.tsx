import type { ReactNode } from "react";
import type { ProductDetail } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { dataOf, useQuery } from "../../data/cache.ts";
import { move, movesFrom } from "../../data/tickets.ts";
import { EditableText } from "../../ui/EditableText.tsx";
import { NamedSelect, Select } from "../../ui/Select.tsx";
import { actorName } from "../../words/events.ts";
import { day } from "../../words/time.ts";
import { isKey, PRIORITY, RESOLUTION, SIZE, STATUS, TYPE, WHO } from "../../words/words.ts";
import type { Edits } from "./useEdits.ts";

function sizeOf(points: number | null): keyof typeof SIZE | "" {
  const text = String(points);
  return isKey(SIZE, text) ? text : "";
}

function Field({ name, children }: { name: string; children: ReactNode }) {
  return (
    <div className="ticket-field">
      <span className="soft small">{name}</span>
      {children}
    </div>
  );
}

export function Fields({ ticket: t, product, edits }: { ticket: Ticket; product: ProductDetail | null; edits: Edits }) {
  const groups = dataOf(useQuery<Ticket[]>(`/tickets?product=${encodeURIComponent(t.key.replace(/-\d+$/, ""))}&type=epic`)) ?? [];
  const save = (change: Parameters<Edits["save"]>[0]) => void edits.save(change);
  return (
    <section className="ticket-fields" aria-label="Details">
      <Field name="Status">
        <Select
          quiet
          label="Status"
          words={STATUS}
          value={t.status}
          only={[t.status, ...movesFrom(t.status, t.assignee)]}
          onChoose={(to) => void move({ ticket: t, to, ...(to === "done" ? { resolution: "done" as const } : {}) })}
        />
      </Field>
      <Field name="Priority">
        <Select quiet label="Priority" words={PRIORITY} value={t.priority} onChoose={(priority) => save({ priority })} />
      </Field>
      <Field name="Who does it">
        <Select quiet label="Who does it" words={WHO} value={t.assignee} onChoose={(assignee) => save({ assignee })} />
      </Field>
      <Field name="Kind">
        <Select quiet label="Kind" words={TYPE} value={t.type} onChoose={(type) => save({ type })} />
      </Field>
      <Field name="Size">
        <Select
          quiet
          label="Size"
          words={SIZE}
          value={sizeOf(t.estimate)}
          empty="Not said"
          onChoose={(points) => save({ estimate: Number(points) })}
          onClear={() => save({ estimate: null })}
        />
      </Field>
      <Field name="Due">
        <input
          type="date"
          className={t.due_on === null ? "field quiet soft" : "field quiet"}
          aria-label="Due"
          value={t.due_on ?? ""}
          onChange={(event) => save({ due_on: event.target.value === "" ? null : event.target.value })}
        />
      </Field>
      <Field name="Milestone">
        <NamedSelect
          quiet
          label="Milestone"
          options={product?.milestones ?? []}
          value={t.milestone_id}
          empty="None"
          onChoose={(milestone_id) => save({ milestone_id })}
        />
      </Field>
      <Field name="Area">
        <NamedSelect
          quiet
          label="Area"
          options={product?.components ?? []}
          value={t.component_id}
          empty="None"
          onChoose={(component_id) => save({ component_id })}
        />
      </Field>
      <Field name="Version">
        <NamedSelect
          quiet
          label="Version"
          // A finished version takes no more tickets.
          options={(product?.releases ?? []).filter((r) => r.released_at === null || r.id === t.release_id)}
          value={t.release_id}
          empty="None"
          onChoose={(release_id) => save({ release_id })}
        />
      </Field>
      <Field name="Group">
        <NamedSelect
          quiet
          label="Group"
          options={groups.filter((g) => g.id !== t.id).map((g) => ({ id: g.id, name: g.title }))}
          value={t.parent_id}
          empty="None"
          onChoose={(parent_id) => save({ parent_id })}
        />
      </Field>
      <Field name="Labels">
        <EditableText
          single
          className="quiet-text"
          label="Labels, with commas between"
          placeholder="None"
          value={t.labels.join(", ")}
          version={t.version}
          onSave={(text, version) =>
            edits.save(
              {
                labels: text
                  .split(",")
                  .map((l) => l.trim())
                  .filter((l) => l !== ""),
              },
              version,
            )
          }
        />
      </Field>
      <Field name="Asked by">
        <span className="ticket-plain">
          {actorName(t.reporter)}, {day(t.created_at)}
          {t.resolution !== null && t.resolution !== "done" && `. ${RESOLUTION[t.resolution]}`}
        </span>
      </Field>
    </section>
  );
}
