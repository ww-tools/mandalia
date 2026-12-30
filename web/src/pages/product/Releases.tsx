import { useState } from "react";
import { Button, Check, Confirm, DateField, EditableText, Labeled, Link, Select, When } from "../../../../vendor/petal/ui";
import type { ProductDetail } from "../../api/shapes.ts";
import type { Release } from "../../api/types/Release.ts";
import type { ReleaseEdit } from "../../api/types/ReleaseEdit.ts";
import type { Status } from "../../api/types/Status.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { attempt, fetched, send, sends, useQuery } from "../../data/cache.ts";
import { bulk } from "../../data/tickets.ts";
import { type Address, go, withQuery } from "../../data/url.ts";
import { openRow } from "../../parts/openRow.ts";
import { count, listed, STATUS } from "../../words/words.ts";
import {
  BUILDING,
  brings,
  byNumber,
  counted,
  holds,
  holdUps,
  type LineUp,
  lineUp,
  news,
  notesOf,
  passedState,
  stateOf,
  VERSION_STATE,
  when,
  whyPassed,
} from "./releaseWords.ts";
import "./milestones.css";
import "./releases.css";

/** The order of the tickets in an open version: what needs the person first. */
const BY_STATE: readonly Status[] = ["needs_you", "in_review", "in_progress", "todo", "backlog", "done"];

/** How many open tickets the next version names before it is opened. */
const NAMED = 4;

interface Shared {
  detail: ProductDetail;
  tickets: readonly Ticket[];
  address: Address;
  line: LineUp;
}

const versionLink = (address: Address, id: number | null): string => withQuery(address, { open: id === null ? null : String(id), ticket: null });

/** Pages outside mandalia that show this version. */
function Outside({ version: v, detail, inUse }: { version: Release; detail: ProductDetail; inUse: boolean }) {
  const github = detail.version_pages.github[v.id];
  // The published page holds one version: what was published last.
  const published =
    inUse && v.released_at !== null && detail.events.some((e) => e.kind === "product.published" && Date.parse(e.at) >= Date.parse(v.released_at ?? ""))
      ? detail.product.public_url
      : null;
  return (
    <>
      {github !== undefined && (
        <Link go={go} href={github}>
          {v.name} on GitHub
        </Link>
      )}
      {published !== null && (
        <Link go={go} href={published} target="_blank" rel="noreferrer">
          Published page
        </Link>
      )}
    </>
  );
}

function News({ version: v, own }: { version: Release; own: readonly Ticket[] }) {
  const kinds = news(own);
  const lines = kinds.length > 0 ? kinds : notesOf(v).length > 0 ? [{ name: "", lines: notesOf(v) }] : [];
  if (lines.length === 0) return v.released_at === null ? null : <p className="soft">No tickets are written down for it.</p>;
  return (
    <section aria-label={`New in ${v.name}`} className="release-news">
      <h5>{v.released_at === null ? "New so far" : "What is new"}</h5>
      {lines.map((kind) => (
        <div key={kind.name}>
          {kind.name !== "" && <h6>{kind.name}</h6>}
          <ul>
            {kind.lines.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </div>
      ))}
    </section>
  );
}

/**
 * A version's tickets by state. Those not finished can be chosen and moved to another version to come.
 * Out of one that was passed over the finished ones can go too, or no version would ever bring them.
 */
function Tickets({ version: v, own, shared }: { version: Release; own: readonly Ticket[]; shared: Shared }) {
  const { address } = shared;
  const { toCome, passed } = shared.line;
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set());
  const [chosen, setChosen] = useState("");
  const targets = v.released_at === null ? toCome.filter((other) => other.id !== v.id) : [];
  const target = targets.find((other) => String(other.id) === chosen) ?? targets.find((other) => byNumber(other, v) > 0) ?? targets[0];
  const movable = (t: Ticket): boolean => t.status !== "done" || passed.includes(v);
  const open = own.filter(movable);
  const keys = open.filter((t) => picked.has(t.key)).map((t) => t.key);
  const pick = (key: string, on: boolean): void => {
    const next = new Set(picked);
    if (on) next.add(key);
    else next.delete(key);
    setPicked(next);
  };
  if (own.length === 0) return null;
  return (
    <>
      {BY_STATE.map((status) => {
        const these = own.filter((t) => t.status === status);
        if (these.length === 0) return null;
        return (
          <section key={status}>
            <h5 className="figures">
              {STATUS[status]} {these.length}
            </h5>
            <ul className="ruled" aria-label={STATUS[status]}>
              {these.map((t) => {
                const to = withQuery(address, { ticket: t.key });
                return (
                  // biome-ignore lint/a11y/useKeyWithClickEvents: the title inside is the same link for the keyboard
                  <li key={t.id} className="release-ticket" onClick={openRow(to)}>
                    {movable(t) && targets.length > 0 && <Check label={`Choose ${t.key}`} checked={picked.has(t.key)} onChange={(on) => pick(t.key, on)} />}
                    <Link go={go} href={to} aria-current={address.query.get("ticket") === t.key ? "page" : undefined}>
                      {t.title}
                    </Link>
                    {/* The check beside one that can move already names it. */}
                    {(!movable(t) || targets.length === 0) && <span className="small soft figures">{t.key}</span>}
                    {status !== "done" && t.waits_for.length > 0 && <span className="small stuck">Waits for {listed(t.waits_for)}</span>}
                  </li>
                );
              })}
            </ul>
          </section>
        );
      })}
      {v.released_at === null && open.length > 0 && target === undefined && <p className="soft">To move a ticket on, add another version under “To come”.</p>}
      {open.length > 0 && target !== undefined && (
        <div className="across">
          <Select label="Move to" items={targets.map((other) => ({ id: String(other.id), name: other.name }))} value={String(target.id)} onChoose={setChosen} />
          <Button
            onPress={async () => {
              if (keys.length === 0) return;
              await bulk(keys, { edit: { release_id: target.id } });
              setPicked(new Set());
            }}>
            {keys.length === 0 ? "Move the chosen" : `Move ${count(keys.length, "ticket")}`}
          </Button>
        </div>
      )}
    </>
  );
}

/** What can be written about a version that is not out. One that was passed over has no day to expect. */
function About({ version: v, passed }: { version: Release; passed: boolean }) {
  const save = async (body: ReleaseEdit): Promise<boolean> => (await attempt(send("PATCH", `/releases/${v.id}`, body, ["state"]))) !== null;
  return (
    <div className="release-edit">
      <Labeled name="Number">
        <EditableText label={`Number of version ${v.name}`} value={v.name} version={0} onSave={(name) => save({ name })} />
      </Labeled>
      <Labeled name="What it brings">
        <EditableText label={`What version ${v.name} brings`} value={v.description} version={0} onSave={(description) => save({ description })} />
      </Labeled>
      {!passed && (
        <DateField label="Expected day" value={v.due_on ?? ""} onSave={(day) => send("PATCH", `/releases/${v.id}`, { due_on: day || null }, ["state"])} />
      )}
    </div>
  );
}

function HoldUps({ version: v, own, shared }: { version: Release; own: readonly Ticket[]; shared: Shared }) {
  const all = holdUps(v, own, shared.line.toCome, shared.tickets, shared.detail.version_pages.download !== null);
  const aside = own.filter((t) => !holds(t)).map((t) => t.key);
  return (
    <section>
      <h5>What holds it up</h5>
      {all.length === 0 ? (
        <p className="soft">Nothing stands in the way. It is waiting for its tickets to be built.</p>
      ) : (
        <ul aria-label="What holds it up">
          {all.map((one) => (
            <li key={`${one.key}${one.words}`}>
              {one.key !== null && (
                <>
                  <Link go={go} href={withQuery(shared.address, { ticket: one.key })}>
                    {one.key}
                  </Link>{" "}
                </>
              )}
              <span className={one.words === "needs you" ? "needs" : undefined}>{one.words}</span>
            </li>
          ))}
        </ul>
      )}
      {aside.length > 0 && (
        <p className="small soft">
          {listed(aside)} {aside.length === 1 ? "waits in the backlog and does" : "wait in the backlog and do"} not hold it up.
        </p>
      )}
    </section>
  );
}

function Opened({ version: v, own, shared, inUse }: { version: Release; own: readonly Ticket[]; shared: Shared; inUse: boolean }) {
  const { detail, tickets } = shared;
  const out = v.released_at !== null;
  const next = shared.line.toCome[0];
  const passed = shared.line.passed.includes(v);
  const filtered = (page: string): string => `/${page}?product=${encodeURIComponent(detail.product.key)}&release=${v.id}`;
  // Any ticket keeps it, also a dropped one or a group.
  const empty = !tickets.some((t) => t.release_id === v.id);
  return (
    <div className="milestone-inside">
      {out ? (
        <p>
          {v.name} is out, so it takes no more tickets. A change for it goes into a version to come
          {next === undefined ? "." : ": "}
          {next !== undefined && (
            <Link go={go} href={versionLink(shared.address, next.id)}>
              {next.name}
            </Link>
          )}
        </p>
      ) : (
        <>
          <About version={v} passed={passed} />
          {!passed && <HoldUps version={v} own={own} shared={shared} />}
        </>
      )}
      <News version={v} own={own} />
      <Tickets version={v} own={own} shared={shared} />
      <p className="across">
        <Outside version={v} detail={detail} inUse={inUse} />
        {!empty && (
          <>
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
          </>
        )}
        {!out && empty && <Confirm name={`Remove ${v.name}`} onYes={() => attempt(send("DELETE", `/releases/${v.id}`, undefined, ["state"]))} />}
      </p>
    </div>
  );
}

function Row({ version: v, mark, shared, inUse = false }: { version: Release; mark?: string; shared: Shared; inUse?: boolean }) {
  const open = shared.address.query.get("open") === String(v.id);
  const own = counted(shared.tickets, v.id);
  const passed = shared.line.passed.includes(v);
  const done = own.filter((t) => t.status === "done").length;
  const left = own.filter((t) => t.status !== "done");
  const building = left.filter((t) => BUILDING.includes(t.status)).length;
  // What is left to do before it can come out; the rest only waits in the backlog.
  const needed = v.released_at === null ? left.filter(holds) : left;
  const aside = left.length - needed.length;
  const share = (part: number) => ({ width: `${own.length === 0 ? 0 : (part / own.length) * 100}%` });
  return (
    <li className="milestone" aria-label={`Version ${v.name}`}>
      <div className="milestone-head">
        <h4 className="release-number figures">
          <Link go={go} href={versionLink(shared.address, open ? null : v.id)} aria-expanded={open}>
            {v.name}
          </Link>
        </h4>
        {mark !== undefined && <strong>{mark}</strong>}
        <span>{passed ? passedState(v) : VERSION_STATE[stateOf(v, own)]}</span>
        {!passed && <span className="soft figures">{when(v)}</span>}
      </div>
      <div className="milestone-facts">
        <p>{brings(v, own)}</p>
        <div className="milestone-far">
          {own.length === 0 ? (
            <p className="small soft">{v.released_at === null ? "No tickets yet" : "No tickets written down"}</p>
          ) : (
            <>
              <div className="milestone-bar" aria-hidden="true">
                <span className="done" style={share(done)} />
                <span className="building" style={share(building)} />
              </div>
              <p className="small figures">
                {done} of {count(own.length, "ticket")} finished{needed.length > 0 && `, ${needed.length} left`}
                {aside > 0 && `, ${aside} in the backlog`}
              </p>
            </>
          )}
        </div>
      </div>
      {passed && <p className="small release-left">{whyPassed(v, shared.line.inUse, own)}</p>}
      {!open && mark === "Next" && needed.length > 0 && (
        <p className="small release-left">
          Left:{" "}
          {needed
            .slice(0, NAMED)
            .map((t) => t.title)
            .join(" · ")}
          {needed.length > NAMED && ` · and ${needed.length - NAMED} more`}
        </p>
      )}
      {open && <Opened version={v} own={own} shared={shared} inUse={inUse} />}
    </li>
  );
}

function AddVersion({ product, address }: { product: string; address: Address }) {
  const [name, setName] = useState("");
  const add = async (): Promise<void> => {
    if (name.trim() === "") return;
    const made = await send<{ id: number }>("POST", `/products/${product}/releases`, { name: name.trim() }, ["state"]);
    setName("");
    // Opened at once, for what it brings and its day.
    go(versionLink(address, made.id), "replace");
  };
  return (
    <form className="across add-named" onSubmit={sends(add)}>
      <input /* petal: Field has no placeholder */
        className="field"
        aria-label="Number of a new version"
        placeholder="New version, like 1.0.0"
        value={name}
        onChange={(event) => setName(event.target.value)}
      />
      <Button submit>Add version</Button>
    </form>
  );
}

function Loaded({ detail, address, tickets }: { detail: ProductDetail; address: Address; tickets: readonly Ticket[] }) {
  const line = lineUp(detail.releases);
  const { inUse, toCome, passed, before } = line;
  const shared: Shared = { detail, tickets, address, line };
  const { download } = detail.version_pages;
  return (
    <div className="stack">
      {download !== null && (
        <p>
          These are mandalia’s own releases.{" "}
          <Link go={go} href={download}>
            Download mandalia
          </Link>
        </p>
      )}
      <section aria-label="In use" className="release-group">
        <h3>In use</h3>
        {inUse === undefined ? (
          <p className="soft">No version is out yet. The first is 0.1.0.</p>
        ) : (
          <ul className="ruled">
            <Row version={inUse} shared={shared} inUse />
          </ul>
        )}
      </section>
      <section aria-label="To come" className="release-group">
        <h3>To come</h3>
        {toCome.length === 0 ? (
          <p className="soft">No version is planned.</p>
        ) : (
          <ul className="ruled">
            {toCome.map((v, at) => (
              <Row key={v.id} version={v} shared={shared} {...(at === 0 ? { mark: "Next" } : {})} />
            ))}
          </ul>
        )}
        <AddVersion product={detail.product.key} address={address} />
      </section>
      {passed.length > 0 && (
        <section aria-label="Not coming out" className="release-group">
          <h3>Not coming out</h3>
          <ul className="ruled">
            {passed.map((v) => (
              <Row key={v.id} version={v} shared={shared} />
            ))}
          </ul>
        </section>
      )}
      {before.length > 0 && (
        <section aria-label="Before" className="release-group">
          <h3>Before</h3>
          <ul className="ruled">
            {before.map((v) => (
              <Row key={v.id} version={v} shared={shared} />
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}

/** A product's versions: the one in use, those to come in order, any that were passed over, and those before. */
export function Releases({ detail, address }: { detail: ProductDetail; address: Address }) {
  const loaded = useQuery<Ticket[]>(`/tickets?product=${detail.product.key}`);
  return (
    <When {...fetched(loaded)} rows={8} height={64}>
      {(tickets) => <Loaded detail={detail} address={address} tickets={tickets} />}
    </When>
  );
}
