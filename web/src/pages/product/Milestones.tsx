import { type DragEvent, useRef, useState } from "react";
import { Button, Check, Confirm, Dialog, EditableText, Field, Labeled, Link, Menu, type MenuItem, Select, When } from "../../../../vendor/petal/ui";
import type { ProductDetail } from "../../api/shapes.ts";
import type { MilestoneEdit } from "../../api/types/MilestoneEdit.ts";
import type { MilestoneRow } from "../../api/types/MilestoneRow.ts";
import type { NewMilestone } from "../../api/types/NewMilestone.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import type { Status } from "../../api/types/Status.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { attempt, fetched, send, sends, useQuery } from "../../data/cache.ts";
import { bulk } from "../../data/tickets.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { openRow } from "../../parts/openRow.ts";
import { day } from "../../words/time.ts";
import { count, listed, STATUS } from "../../words/words.ts";
import { MILESTONE, outlook } from "./milestoneWords.ts";
import "./milestones.css";

/** The order in which an open milestone shows its tickets: what needs the person first. */
const BY_STATE: readonly Status[] = ["needs_you", "in_review", "in_progress", "todo", "backlog", "done"];

const change = (m: MilestoneRow, body: MilestoneEdit) => send("PATCH", `/milestones/${m.id}`, body, ["state", "tickets"]);

/** Puts tickets into a milestone, or with null takes them out. */
const put = (keys: readonly string[], milestone_id: number | null): void => {
  if (keys.length > 0) void bulk(keys, { edit: { milestone_id } });
};

interface Drag {
  start: (event: DragEvent, keys: readonly string[]) => void;
  end: () => void;
  /** What makes an element take the tickets being dragged into `milestone`. */
  into: (milestone: number | null) => { onDragOver: (event: DragEvent) => void; onDrop: (event: DragEvent) => void };
}

function useTicketDrag(): Drag {
  // Not state: the first "drag over" can come before anything is drawn again.
  const keys = useRef<readonly string[]>([]);
  return {
    start: (event, dragged) => {
      event.dataTransfer.setData("text/plain", dragged.join(" "));
      event.dataTransfer.effectAllowed = "move";
      keys.current = dragged;
    },
    end: () => {
      keys.current = [];
    },
    into: (milestone) => ({
      onDragOver: (event) => {
        if (keys.current.length > 0) event.preventDefault();
      },
      onDrop: (event) => {
        event.preventDefault();
        put(keys.current, milestone);
        keys.current = [];
      },
    }),
  };
}

const waits = (t: Ticket): boolean => t.status !== "done" && t.waits_for.length > 0;

function TicketLine({ ticket: t, address, drag, out }: { ticket: Ticket; address: Address; drag: Drag; out: boolean }) {
  const to = withQuery(address, { ticket: t.key });
  return (
    // biome-ignore lint/a11y/useKeyWithClickEvents: the title inside is the same link for the keyboard
    <li className="milestone-ticket" draggable onDragStart={(event) => drag.start(event, [t.key])} onDragEnd={drag.end} onClick={openRow(to)}>
      <Link go={go} href={to} aria-current={address.query.get("ticket") === t.key ? "page" : undefined}>
        {t.title}
      </Link>
      <span className="small soft figures">
        {t.key}, {t.estimate === null ? "no size yet" : count(t.estimate, "point")}
      </span>
      {waits(t) && <span className="small stuck">Waits for {listed(t.waits_for)}</span>}
      {out && (
        <Button kind="bare" onPress={() => put([t.key], null)}>
          Take out
        </Button>
      )}
    </li>
  );
}

/** What needs the person, and what waits for another ticket. */
function InTheWay({ tickets, address }: { tickets: readonly Ticket[]; address: Address }) {
  const stuck = tickets.filter((t) => t.status === "needs_you" || waits(t));
  return (
    <section>
      <h4>In the way</h4>
      {stuck.length === 0 ? (
        <p className="soft">Nothing stands in the way.</p>
      ) : (
        <ul aria-label="In the way">
          {stuck.map((t) => (
            <li key={t.id}>
              <Link go={go} href={withQuery(address, { ticket: t.key })}>
                {t.key}
              </Link>{" "}
              <span className={t.status === "needs_you" ? "needs" : "stuck"}>
                {t.status === "needs_you" ? "needs you" : `waits for ${listed(t.waits_for)}`}
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function Opened({
  milestone: m,
  tickets,
  address,
  drag,
  loose,
}: {
  milestone: MilestoneRow;
  tickets: readonly Ticket[];
  address: Address;
  drag: Drag;
  loose: number;
}) {
  const save = async (body: MilestoneEdit): Promise<boolean> => (await attempt(change(m, body))) !== null;
  const date = (value: string): string | null => (value === "" ? null : value);
  const filtered = (page: string): string => `/${page}?product=${encodeURIComponent(address.path.split("/")[2] ?? "")}&milestone=${m.id}`;
  return (
    <div className="milestone-inside">
      <div className="milestone-edit">
        <Labeled name="Name">
          <EditableText label={`Name of milestone ${m.name}`} value={m.name} version={0} onSave={(name) => save({ name })} />
        </Labeled>
        <Labeled name="What it brings">
          <EditableText label={`What ${m.name} brings`} value={m.description} version={0} onSave={(description) => save({ description })} />
        </Labeled>
        <Field type="date" label="First day" value={m.starts_on ?? ""} onChange={(value) => void save({ starts_on: date(value) })} />
        <Field type="date" label="Last day" value={m.due_on ?? ""} onChange={(value) => void save({ due_on: date(value) })} />
      </div>
      {m.try_it !== "" && <p>To try when it is done: {m.try_it}</p>}
      <InTheWay tickets={tickets} address={address} />
      {BY_STATE.map((status) => {
        const own = tickets.filter((t) => t.status === status);
        if (own.length === 0) return null;
        return (
          <section key={status}>
            <h4 className="figures">
              {STATUS[status]} {own.length}
            </h4>
            <ul className="ruled" aria-label={STATUS[status]}>
              {own.map((t) => (
                <TicketLine key={t.id} ticket={t} address={address} drag={drag} out />
              ))}
            </ul>
          </section>
        );
      })}
      <p className="across">
        {loose > 0 && m.finished_at === null && (
          <a className="button" href="#in-no-milestone">
            Add tickets
          </a>
        )}
        <span className="soft">Only these tickets on</span>
        <Link go={go} href={filtered("board")}>
          Board
        </Link>
        <Link go={go} href={filtered("list")}>
          List
        </Link>
        <Link go={go} href={filtered("timeline")}>
          Timeline
        </Link>
        <Link go={go} href={filtered("reports")}>
          Reports
        </Link>
      </p>
    </div>
  );
}

/** Done, being built and not started, as one bar with words. */
function Progress({ milestone: m }: { milestone: MilestoneRow }) {
  const points = m.points_done + m.points_building + m.points_waiting;
  const share = (part: number) => ({ width: `${points === 0 ? 0 : (part / points) * 100}%` });
  const waiting = m.open - m.building;
  return (
    <>
      <div className="milestone-bar" aria-hidden="true">
        <span className="done" style={share(m.points_done)} />
        <span className="building" style={share(m.points_building)} />
      </div>
      {m.open + m.done > 0 && (
        <p className="small figures">
          Tickets: {m.done} done, {m.building} being built, {waiting} not started. Points: {m.points_done} done, {m.points_building} being built,{" "}
          {m.points_waiting} not started.
        </p>
      )}
    </>
  );
}

interface RowProps {
  milestone: MilestoneRow;
  next: boolean;
  items: MenuItem[];
  tickets: readonly Ticket[];
  address: Address;
  drag: Drag;
  loose: number;
}

function Row({ milestone: m, next, items, tickets, address, drag, loose }: RowProps) {
  const open = address.query.get("open") === String(m.id);
  const finished = m.finished_at !== null;
  const ahead = finished ? null : outlook(m);
  return (
    <li className="milestone" {...(finished ? {} : drag.into(m.id))} aria-label={m.name}>
      <div className="milestone-head">
        <h3>
          <Link go={go} href={withQuery(address, { open: open ? null : String(m.id), ticket: null })} aria-expanded={open}>
            {m.name}
          </Link>
        </h3>
        {next && <strong>Next</strong>}
        <span className="soft">{m.finished_at === null ? MILESTONE[m.state] : `Finished ${day(m.finished_at)}`}</span>
        {ahead !== null && ahead.overdue !== null && <strong className="needs figures">{ahead.overdue}</strong>}
        <Menu name="More" label={`More for ${m.name}`} items={items} />
      </div>
      <div className="milestone-facts">
        <p>{m.description}</p>
        <div className="milestone-far">
          {ahead === null ? (
            <p className="small soft figures">
              {count(m.done, "ticket")}, {count(m.points_done, "point")}
              {m.try_it !== "" && `. Try it: ${m.try_it}`}
            </p>
          ) : (
            <>
              <Progress milestone={m} />
              <p className="small milestone-outlook figures">
                {ahead.lines.map((line) => (
                  <span key={line.text} className={line.behind ? "stuck" : "soft"}>
                    {line.text}
                  </span>
                ))}
              </p>
            </>
          )}
        </div>
      </div>
      {open && <Opened milestone={m} tickets={tickets} address={address} drag={drag} loose={loose} />}
    </li>
  );
}

/** The tickets in no milestone: several are put into one at once, by the button or by dragging. */
function Loose({ tickets, into, address, drag }: { tickets: readonly Ticket[]; into: readonly MilestoneRow[]; address: Address; drag: Drag }) {
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [chosen, setChosen] = useState("");
  const keys = tickets.filter((t) => picked.has(t.key)).map((t) => t.key);
  const target = into.find((m) => String(m.id) === chosen) ?? into.find((m) => String(m.id) === address.query.get("open")) ?? into[0];
  const pick = (key: string, on: boolean): void => {
    const next = new Set(picked);
    if (on) next.add(key);
    else next.delete(key);
    setPicked(next);
  };
  return (
    <section id="in-no-milestone" className="milestone-loose" aria-label="In no milestone" {...drag.into(null)}>
      <h3 className="figures">In no milestone {tickets.length}</h3>
      {tickets.length === 0 ? (
        <p className="soft">Every open ticket is in a milestone. Drag one here to take it out.</p>
      ) : (
        <ul className="ruled">
          {tickets.map((t) => (
            <li
              key={t.id}
              className="milestone-ticket"
              draggable
              onDragStart={(event) => drag.start(event, picked.has(t.key) ? keys : [t.key])}
              onDragEnd={drag.end}>
              <Check label={`Choose ${t.key}`} checked={picked.has(t.key)} onChange={(on) => pick(t.key, on)} />
              <Link go={go} href={withQuery(address, { ticket: t.key })}>
                {t.title}
              </Link>
              <span className="small soft figures">{t.estimate === null ? "no size yet" : count(t.estimate, "point")}</span>
            </li>
          ))}
        </ul>
      )}
      {tickets.length > 0 && target !== undefined && (
        <div className="across">
          <Select label="Into" items={into.map((m) => ({ id: String(m.id), name: m.name }))} value={String(target.id)} onChoose={setChosen} />
          <Button
            onPress={() => {
              if (keys.length === 0) return;
              put(keys, target.id);
              setPicked(new Set());
            }}>
            {keys.length === 0 ? "Put the chosen in" : `Put ${count(keys.length, "ticket")} in`}
          </Button>
        </div>
      )}
    </section>
  );
}

interface Asked {
  what: "finish" | "remove";
  milestone: MilestoneRow;
}

/** Finishing or removing one with open tickets: they need somewhere to go. */
function WhereTo({
  asked,
  others,
  onClose,
  onDone,
}: {
  asked: Asked;
  others: readonly MilestoneRow[];
  onClose: () => void;
  onDone: (to: string) => Promise<unknown>;
}) {
  const [to, setTo] = useState("");
  const n = asked.milestone.open;
  return (
    <>
      <Select
        label={`Its ${count(n, "open ticket")} ${n === 1 ? "goes" : "go"} to`}
        items={others.filter((m) => m.finished_at === null).map((m) => ({ id: String(m.id), name: m.name }))}
        empty="No milestone"
        value={to}
        onChoose={setTo}
      />
      <div className="across">
        {asked.what === "remove" ? (
          <Confirm name="Remove milestone" onYes={() => onDone(to)} />
        ) : (
          <Button kind="main" onPress={() => onDone(to)}>
            Finish it
          </Button>
        )}
        <Button kind="bare" onPress={onClose}>
          Cancel
        </Button>
      </div>
    </>
  );
}

function AddMilestone({ product, address }: { product: ProductCard; address: Address }) {
  const [name, setName] = useState("");
  const add = async (): Promise<void> => {
    if (name.trim() === "") return;
    const made = await send<{ id: number }>("POST", `/products/${product.key}/milestones`, { name: name.trim(), description: "" } satisfies NewMilestone, [
      "state",
    ]);
    setName("");
    // Opened at once, for what it brings and its days.
    go(withQuery(address, { open: String(made.id) }), "replace");
  };
  return (
    <form className="across add-named" onSubmit={sends(add)}>
      <input /* petal: Field has no placeholder */
        className="field"
        aria-label="Name of a new milestone"
        placeholder="Name of a new milestone"
        value={name}
        onChange={(event) => setName(event.target.value)}
      />
      <Button submit>Add milestone</Button>
    </form>
  );
}

interface Props {
  product: ProductCard;
  milestones: ProductDetail["milestones"];
  address: Address;
}

function Loaded({ product, milestones, address, tickets }: Props & { tickets: readonly Ticket[] }) {
  const drag = useTicketDrag();
  const [asked, setAsked] = useState<Asked | null>(null);
  const [asking, setAsking] = useState(false);
  const going = milestones.filter((m) => m.finished_at === null);
  const finished = milestones.filter((m) => m.finished_at !== null).sort((a, b) => (b.finished_at ?? "").localeCompare(a.finished_at ?? ""));
  const counted = tickets.filter((t) => t.type !== "epic" && t.resolution !== "dropped" && t.resolution !== "duplicate");
  const loose = counted.filter((t) => t.milestone_id === null && t.status !== "done");

  const order = (ids: number[]) => void attempt(send("POST", `/products/${product.key}/milestones/order`, { ids }, ["state"]));
  const swap = (at: number, by: number): void => {
    const ids = going.map((m) => m.id);
    const [moved] = ids.splice(at, 1);
    if (moved === undefined) return;
    ids.splice(at + by, 0, moved);
    order([...ids, ...finished.map((m) => m.id)]);
  };
  const remove = async (m: MilestoneRow, to: string): Promise<void> => {
    const where = m.open === 0 ? "" : `?open_to=${to === "" ? "none" : to}`;
    if ((await attempt(send("DELETE", `/milestones/${m.id}${where}`, undefined, ["state", "tickets"]))) !== null) setAsking(false);
  };
  const finish = async (m: MilestoneRow, to: string): Promise<void> => {
    const body: MilestoneEdit = m.open === 0 ? { finished: true } : { finished: true, open_to: to === "" ? null : Number(to) };
    if ((await attempt(change(m, body))) !== null) setAsking(false);
  };
  const ask = (what: Asked["what"], milestone: MilestoneRow): void => {
    setAsked({ what, milestone });
    setAsking(true);
  };
  const removing = (m: MilestoneRow): MenuItem =>
    m.open > 0 ? { name: "Remove…", act: () => ask("remove", m) } : { name: "Remove", forever: true, act: () => void remove(m, "") };
  const menu = (m: MilestoneRow, at: number): MenuItem[] => [
    ...(at > 0 ? [{ name: "Move up", act: () => swap(at, -1) }] : []),
    ...(at < going.length - 1 ? [{ name: "Move down", act: () => swap(at, 1) }] : []),
    { name: m.open > 0 ? "Finish it…" : "Finish it", act: () => (m.open > 0 ? ask("finish", m) : void finish(m, "")) },
    removing(m),
  ];
  const row = (m: MilestoneRow, items: MenuItem[], next = false) => (
    <Row
      key={m.id}
      milestone={m}
      next={next}
      items={items}
      tickets={counted.filter((t) => t.milestone_id === m.id)}
      address={address}
      drag={drag}
      loose={loose.length}
    />
  );
  return (
    <div className="stack">
      {milestones.length === 0 && <p className="soft">No milestones yet. A milestone is a step on the way, such as the first version you can use.</p>}
      {going.some((m) => m.ready_on !== null) && <p className="small soft">Estimates follow the pace of the last two weeks, one milestone after the other.</p>}
      {going.length > 0 && (
        <ul className="ruled" aria-label="Milestones">
          {going.map((m, at) => row(m, menu(m, at), at === 0))}
        </ul>
      )}
      <AddMilestone product={product} address={address} />
      {finished.length > 0 && (
        // Open while one of them is, so that an address leads to it.
        <details className="milestones-finished" open={finished.some((m) => String(m.id) === address.query.get("open")) || undefined}>
          <summary className="figures">Finished {finished.length}</summary>
          <ul className="ruled" aria-label="Finished">
            {finished.map((m) => row(m, [{ name: "Open again", act: () => void attempt(change(m, { finished: false })) }, removing(m)]))}
          </ul>
        </details>
      )}
      {milestones.length > 0 && <Loose tickets={loose} into={going} address={address} drag={drag} />}
      <Dialog
        title={asked === null ? "" : `${asked.what === "remove" ? "Remove" : "Finish"} “${asked.milestone.name}”`}
        open={asking}
        onClose={() => setAsking(false)}>
        {asked !== null && (
          <WhereTo
            asked={asked}
            others={milestones.filter((m) => m.id !== asked.milestone.id)}
            onClose={() => setAsking(false)}
            onDone={(to) => (asked.what === "remove" ? remove : finish)(asked.milestone, to)}
          />
        )}
      </Dialog>
    </div>
  );
}

export function Milestones(props: Props) {
  const loaded = useQuery<Ticket[]>(`/tickets?product=${props.product.key}`);
  return (
    <When {...fetched(loaded)} rows={8} height={64}>
      {(tickets) => <Loaded {...props} tickets={tickets} />}
    </When>
  );
}
