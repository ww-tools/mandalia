import { useState } from "react";
import { Button, Confirm, Dialog, EditableText, Labeled, Link, Menu, type MenuItem, Select, When } from "../../../../vendor/petal/ui";
import type { AreaEdit } from "../../api/types/AreaEdit.ts";
import type { AreaRow } from "../../api/types/AreaRow.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { attempt, fetched, send, sends, useQuery } from "../../data/cache.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { openRow } from "../../parts/openRow.ts";
import { day } from "../../words/time.ts";
import { count, STATUS } from "../../words/words.ts";
import { BY_STATE } from "./Milestones.tsx";
import "./areas.css";

const change = (a: AreaRow, body: AreaEdit) => send("PATCH", `/components/${a.id}`, body, ["state", "tickets"]);

/** The area with most open work first. */
const byOpenWork = (a: AreaRow, b: AreaRow): number => b.open - a.open || a.name.localeCompare(b.name);

function Opened({ area: a, tickets, address, product }: { area: AreaRow; tickets: readonly Ticket[]; address: Address; product: ProductCard }) {
  const save = async (body: AreaEdit): Promise<boolean> => (await attempt(change(a, body))) !== null;
  const filtered = (page: string): string => `/${page}?product=${encodeURIComponent(product.key)}&area=${a.id}`;
  return (
    <div className="area-inside">
      <div className="area-edit">
        <Labeled name="Name">
          <EditableText label={`Name of area ${a.name}`} value={a.name} version={0} onSave={(name) => save({ name })} />
        </Labeled>
        <Labeled name="What belongs to it">
          <EditableText label={`What belongs to ${a.name}`} value={a.description} version={0} onSave={(description) => save({ description })} />
        </Labeled>
      </div>
      {tickets.length === 0 && <p className="soft">No tickets yet.</p>}
      {BY_STATE.map((status) => {
        const own = tickets.filter((t) => t.status === status);
        if (own.length === 0) return null;
        return (
          <section key={status}>
            <h4 className="figures">
              {STATUS[status]} {own.length}
            </h4>
            <ul className="ruled" aria-label={STATUS[status]}>
              {own.map((t) => {
                const to = withQuery(address, { ticket: t.key });
                return (
                  // biome-ignore lint/a11y/useKeyWithClickEvents: the title inside is the same link for the keyboard
                  <li key={t.id} className="area-ticket" onClick={openRow(to)}>
                    <Link go={go} href={to} aria-current={address.query.get("ticket") === t.key ? "page" : undefined}>
                      {t.title}
                    </Link>
                    <span className="small soft figures">
                      {t.key}
                      {t.type === "bug" ? ", bug" : ""}
                    </span>
                  </li>
                );
              })}
            </ul>
          </section>
        );
      })}
      <p className="across">
        <span className="soft">Only these tickets on</span>
        <Link go={go} href={filtered("board")}>
          Board
        </Link>
        <Link go={go} href={filtered("list")}>
          List
        </Link>
      </p>
    </div>
  );
}

interface RowProps {
  area: AreaRow;
  /** The most open tickets any area has: its bar is full. */
  most: number;
  items: MenuItem[];
  tickets: readonly Ticket[];
  address: Address;
  product: ProductCard;
}

function Row({ area: a, most, items, tickets, address, product }: RowProps) {
  const open = address.query.get("open") === String(a.id);
  return (
    <li className="area" aria-label={a.name}>
      <div className="area-head">
        <h3>
          <Link go={go} href={withQuery(address, { open: open ? null : String(a.id), ticket: null })} aria-expanded={open}>
            {a.name}
          </Link>
        </h3>
        <Menu name="More" label={`More for ${a.name}`} items={items} />
      </div>
      <div className="area-facts">
        {/* Opened, the line stands below, where it is changed. */}
        <p className={a.description === "" ? "soft" : undefined}>{open ? "" : a.description || "Nothing says yet what belongs here."}</p>
        <div className="area-work">
          <div className="area-bar" aria-hidden="true">
            <span style={{ width: `${most === 0 ? 0 : (a.open / most) * 100}%` }} />
          </div>
          <p className="small figures">
            {a.open} open, {a.done} finished, {count(a.bugs, "open bug")}
          </p>
          {a.changed_at !== null && <p className="small soft figures">Last change {day(a.changed_at)}</p>}
        </div>
      </div>
      {open && <Opened area={a} tickets={tickets} address={address} product={product} />}
    </li>
  );
}

interface Asked {
  what: "join" | "remove";
  area: AreaRow;
}

/** Where the tickets of an area that goes are to be. */
function WhereTo({
  asked: { what, area },
  held,
  others,
  onClose,
  onDone,
}: {
  asked: Asked;
  /** How many tickets it holds, of every kind and state. */
  held: number;
  others: readonly AreaRow[];
  onClose: () => void;
  onDone: (to: string) => Promise<unknown>;
}) {
  const [to, setTo] = useState("");
  const tickets = held === 1 ? "Its ticket" : `Its ${held} tickets`;
  return (
    <>
      {others.length === 0 ? (
        <p>
          {tickets} {held === 1 ? "needs" : "need"} another area to go to. Add one first.
        </p>
      ) : (
        <>
          {what === "join" && held > 0 && (
            <p>
              {tickets} {held === 1 ? "moves" : "move"} there, and {area.name} is gone.
            </p>
          )}
          <Select
            label={what === "join" ? "Join into" : `${tickets} ${held === 1 ? "goes" : "go"} to`}
            items={others.map((a) => ({ id: String(a.id), name: a.name }))}
            empty="Choose an area"
            value={to}
            onChoose={setTo}
          />
        </>
      )}
      <div className="across">
        {to !== "" &&
          (what === "remove" ? (
            <Confirm name="Remove area" onYes={() => onDone(to)} />
          ) : (
            <Button kind="main" onPress={() => onDone(to)}>
              Join them
            </Button>
          ))}
        <Button kind="bare" onPress={onClose}>
          Cancel
        </Button>
      </div>
    </>
  );
}

function AddArea({ product, address }: { product: ProductCard; address: Address }) {
  const [name, setName] = useState("");
  const add = async (): Promise<void> => {
    if (name.trim() === "") return;
    const made = await send<{ id: number }>("POST", `/products/${product.key}/components`, { name: name.trim() }, ["state"]);
    setName("");
    // Opened at once, to say what belongs to it.
    go(withQuery(address, { open: String(made.id) }), "replace");
  };
  return (
    <form className="across add-named" onSubmit={sends(add)}>
      <input /* petal: Field has no placeholder */
        className="field"
        aria-label="Name of a new area"
        placeholder="Name of a new area"
        value={name}
        onChange={(event) => setName(event.target.value)}
      />
      <Button submit>Add area</Button>
    </form>
  );
}

interface Props {
  product: ProductCard;
  areas: readonly AreaRow[];
  address: Address;
}

function Loaded({ product, areas, address, tickets }: Props & { tickets: readonly Ticket[] }) {
  const [asked, setAsked] = useState<Asked | null>(null);
  const [asking, setAsking] = useState(false);
  const ordered = [...areas].sort(byOpenWork);
  const first = ordered[0];
  const open = areas.reduce((n, a) => n + a.open, 0);
  const counted = tickets.filter((t) => t.type !== "epic" && t.resolution !== "dropped" && t.resolution !== "duplicate");
  const held = (a: AreaRow): number => tickets.filter((t) => t.component_id === a.id).length;

  const remove = async (a: AreaRow, to: string): Promise<void> => {
    const where = to === "" ? "" : `?move_to=${to}`;
    if ((await attempt(send("DELETE", `/components/${a.id}${where}`, undefined, ["state", "tickets"]))) === null) return;
    setAsking(false);
    // Whoever had it open sees where its tickets went.
    if (address.query.get("open") === String(a.id)) go(withQuery(address, { open: to }), "replace");
  };
  const ask = (what: Asked["what"], area: AreaRow): void => {
    setAsked({ what, area });
    setAsking(true);
  };
  const menu = (a: AreaRow): MenuItem[] => [
    ...(areas.length > 1 ? [{ name: "Join into…", act: () => ask("join", a) }] : []),
    held(a) > 0 ? { name: "Remove…", act: () => ask("remove", a) } : { name: "Remove", forever: true, act: () => void remove(a, "") },
  ];
  return (
    <div className="stack">
      {first === undefined ? (
        <p className="soft">No areas yet. An area is one part of the product, such as its screens.</p>
      ) : (
        <p className="figures">
          {first.open === 0 ? "No area has open work." : `Most open work is in ${first.name}: ${first.open} of ${count(open, "open ticket")}.`}
        </p>
      )}
      {ordered.length > 0 && (
        <ul className="ruled" aria-label="Areas">
          {ordered.map((a) => (
            <Row
              key={a.id}
              area={a}
              most={first?.open ?? 0}
              items={menu(a)}
              tickets={counted.filter((t) => t.component_id === a.id)}
              address={address}
              product={product}
            />
          ))}
        </ul>
      )}
      <AddArea product={product} address={address} />
      <Dialog
        title={asked === null ? "" : asked.what === "remove" ? `Remove “${asked.area.name}”` : `Join “${asked.area.name}” into another area`}
        open={asking}
        onClose={() => setAsking(false)}>
        {asked !== null && (
          <WhereTo
            key={`${asked.what} ${asked.area.id}`}
            asked={asked}
            held={held(asked.area)}
            others={ordered.filter((a) => a.id !== asked.area.id)}
            onClose={() => setAsking(false)}
            onDone={(to) => remove(asked.area, to)}
          />
        )}
      </Dialog>
    </div>
  );
}

export function Areas(props: Props) {
  const loaded = useQuery<Ticket[]>(`/tickets?product=${props.product.key}`);
  return (
    <When {...fetched(loaded)} rows={6} height={64}>
      {(tickets) => <Loaded {...props} tickets={tickets} />}
    </When>
  );
}
