import type { ReactNode } from "react";
import { EditableText, Field, Link, Select } from "../../../../vendor/petal/ui";
import type { ProductDetail, State } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { dataOf, useQuery } from "../../data/cache.ts";
import { move, movesFrom } from "../../data/tickets.ts";
import { go } from "../../data/url.ts";
import { actorName } from "../../words/events.ts";
import { day } from "../../words/time.ts";
import { isKey, only, PRIORITY, RESOLUTION, SIZE, STATUS, TYPE, WHO } from "../../words/words.ts";
import { lineUp } from "../product/releaseWords.ts";
import { MoveProduct } from "./MoveProduct.tsx";
import type { Edits } from "./useEdits.ts";

/** The things the person named: milestones, areas, versions. A list knows their ids as words. */
function named(things: readonly { id: number; name: string }[]): { id: string; name: string }[] {
  return things.map((thing) => ({ id: String(thing.id), name: thing.name }));
}

const chosen = (id: string): number | null => (id === "" ? null : Number(id));

function sizeOf(points: number | null): keyof typeof SIZE | "" {
  const text = String(points);
  return isKey(SIZE, text) ? text : "";
}

/** `wide` takes a line of its own. */
function Row({ name, wide, children }: { name: string; wide?: boolean; children: ReactNode }) {
  return (
    <div className={wide ? "ticket-field wide" : "ticket-field"}>
      <span className="soft small">{name}</span>
      {children}
    </div>
  );
}

interface Props {
  ticket: Ticket;
  product: ProductDetail | null;
  products: State["products"];
  edits: Edits;
}

export function Fields({ ticket: t, product, products, edits }: Props) {
  const groups = dataOf(useQuery<Ticket[]>(`/tickets?product=${encodeURIComponent(t.key.replace(/-\d+$/, ""))}&type=epic`)) ?? [];
  const version = product?.releases.find((r) => r.id === t.release_id);
  const area = product?.components.find((a) => a.id === t.component_id);
  const { toCome } = lineUp(product?.releases ?? []);
  const save = (change: Parameters<Edits["save"]>[0]) => void edits.save(change);
  return (
    <section className="ticket-fields unnamed" aria-label="Details">
      <Row name="Product" wide>
        {/* A group, and what updates or undoes something in its product, stay where they are. */}
        {t.type === "epic" || t.takes !== null ? (
          <span className="ticket-plain">{products.find((p) => p.id === t.product_id)?.name}</span>
        ) : (
          <MoveProduct ticket={t} products={products} />
        )}
      </Row>
      {t.old_keys.length > 0 && (
        <Row name="Old number" wide>
          <span className="ticket-plain">{t.old_keys.join(", ")}</span>
        </Row>
      )}
      <Row name="Status">
        <Select
          quiet
          label="Status"
          words={only(STATUS, [t.status, ...movesFrom(t.status, t.assignee)])}
          value={t.status}
          onChoose={(to) => void move({ ticket: t, to, ...(to === "done" ? { resolution: "done" as const } : {}) })}
        />
      </Row>
      <Row name="Priority">
        <Select quiet label="Priority" words={PRIORITY} value={t.priority} onChoose={(priority) => save({ priority })} />
      </Row>
      <Row name="Who does it">
        <Select quiet label="Who does it" words={WHO} value={t.assignee} onChoose={(assignee) => save({ assignee })} />
      </Row>
      <Row name="Kind">
        <Select quiet label="Kind" words={TYPE} value={t.type} onChoose={(type) => save({ type })} />
      </Row>
      <Row name="Size">
        <Select
          quiet
          label="Size"
          words={SIZE}
          value={sizeOf(t.estimate)}
          empty="Not said"
          onChoose={(points) => save({ estimate: points === "" ? null : Number(points) })}
        />
      </Row>
      <Row name="Due">
        <span className={t.due_on === null ? "soft" : undefined}>
          <Field type="date" label="Due" value={t.due_on ?? ""} onChange={(due) => save({ due_on: due === "" ? null : due })} />
        </span>
      </Row>
      <Row name="Milestone">
        <Select
          quiet
          label="Milestone"
          // Choosing a finished one opens it again, so the list says which those are. Not beside the chosen
          // one: the longer words would be cut off.
          items={named(
            (product?.milestones ?? []).map((m) => ({ id: m.id, name: m.finished_at === null || m.id === t.milestone_id ? m.name : `${m.name} (finished)` })),
          )}
          value={String(t.milestone_id ?? "")}
          empty="None"
          onChoose={(id) => save({ milestone_id: chosen(id) })}
        />
      </Row>
      <Row name="Area">
        <Select
          quiet
          label="Area"
          items={named(product?.components ?? [])}
          value={String(t.component_id ?? "")}
          empty="None"
          onChoose={(id) => save({ component_id: chosen(id) })}
        />
        {product !== null && area !== undefined && (
          <Link go={go} href={`/products/${product.product.key}/areas?open=${area.id}`} className="small">
            About<span className="unseen"> {area.name}</span>
          </Link>
        )}
      </Row>
      <Row name="Version">
        <Select
          quiet
          label="Version"
          // Only what can still come out takes a ticket.
          items={named((product?.releases ?? []).filter((r) => r.id === t.release_id || toCome.includes(r)))}
          value={String(t.release_id ?? "")}
          empty="None"
          onChoose={(id) => save({ release_id: chosen(id) })}
        />
        {product !== null && version !== undefined && (
          <Link go={go} href={`/products/${product.product.key}/releases?open=${version.id}`} className="small">
            About {version.name}
          </Link>
        )}
      </Row>
      <Row name="Group">
        <Select
          quiet
          label="Group"
          items={named(groups.filter((g) => g.id !== t.id).map((g) => ({ id: g.id, name: g.title })))}
          value={String(t.parent_id ?? "")}
          empty="None"
          onChoose={(id) => save({ parent_id: chosen(id) })}
        />
      </Row>
      <Row name="Labels">
        <div className="ticket-labels">
          <EditableText
            label="Labels, with commas between"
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
        </div>
      </Row>
      <Row name="Asked by">
        <span className="ticket-plain">
          {actorName(t.reporter)}, {day(t.created_at)}
          {t.resolution !== null && t.resolution !== "done" && `. ${RESOLUTION[t.resolution]}`}
        </span>
      </Row>
    </section>
  );
}
