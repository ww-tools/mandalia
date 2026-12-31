import { useEffect, useRef } from "react";
import { Button, EditableText, Link, toast, When } from "../../../../vendor/petal/ui";
import type { ProductDetail, State, TicketDetail } from "../../api/shapes.ts";
import type { Measured } from "../../api/types/Measured.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { dataOf, fetched, forget, send, useQuery } from "../../data/cache.ts";
import { useDraft } from "../../data/draft.ts";
import { go, useAddress, withQuery } from "../../data/url.ts";
import { QuestionView } from "../../parts/QuestionView.tsx";
import { Reply } from "../../parts/Reply.tsx";
import { TicketWork } from "../../parts/TicketWork.tsx";
import { CANNOT_START, listed } from "../../words/words.ts";
import { Attempts } from "./Attempts.tsx";
import { Comments } from "./Comments.tsx";
import { ConflictNote } from "./ConflictNote.tsx";
import { Criteria } from "./Criteria.tsx";
import { Fields } from "./Fields.tsx";
import { Files } from "./Files.tsx";
import { History } from "./History.tsx";
import { Children, Links } from "./Links.tsx";
import { useBeside } from "./useBeside.ts";
import { useEdits } from "./useEdits.ts";

/** Of a change to mandalia itself: the version that brings it. It is in use only once that one is installed. */
function arrival(t: Ticket, product: ProductDetail): string {
  const version = product.releases.find((r) => r.id === t.release_id);
  return version === undefined || version.released_at === null ? "Comes with the next version of mandalia" : `Came with mandalia ${version.name}`;
}

/** What a performance hunt's ticket won, in one sentence. */
function speed({ conditions: [own] }: Measured): string | null {
  const n = (x: number) => x.toLocaleString("en-US", { maximumSignificantDigits: 3 });
  return own === undefined ? null : `${own.condition.replace(/\.$/, "")} takes ${n(own.after)} ${own.unit}. It took ${n(own.before)}.`;
}

/** What the finished ticket changed, and the way back. `own` is a ticket of mandalia itself. */
function Outcome({ ticket: t, measured, product, own }: { ticket: Ticket; measured: Measured | null; product: ProductDetail | null; own: boolean }) {
  const undo = async (): Promise<void> => {
    const made = await send<Ticket>("POST", `/tickets/${t.key}/undo`, undefined, ["tickets"]);
    toast(`${made.key} will take this change back.`);
  };
  // A change that needed nothing merged, such as a newer library, is finished all the same.
  const changed = t.merged_commit !== null || (t.resolution === "done" && t.plain_summary !== null);
  if (t.plain_summary === null && t.merged_commit === null) return null;
  // Only what went in is faster now: not what was dropped, nor what still waits.
  const won = t.resolution === "done" && measured !== null ? speed(measured) : null;
  return (
    <section className="outcome">
      <h2>What changed</h2>
      {won !== null && <p>{won}</p>}
      {own ? (
        <>
          {t.plain_summary !== null && <p>{t.plain_summary}</p>}
          {changed && product !== null && <p className="soft">{arrival(t, product)}</p>}
        </>
      ) : (
        <p>{t.plain_summary ?? "The change is in the product."}</p>
      )}
      {t.merged_commit !== null && (
        <p>
          <Button onPress={undo}>Undo this change</Button>
        </p>
      )}
    </section>
  );
}

/** A ticket that waits for the person without asking anything: what they bring puts it back to work. */
function Waiting({ ticket: t }: { ticket: Ticket }) {
  const draft = useDraft(
    `answer-${t.id}`,
    [t.key, ...t.old_keys].map((k) => `answer-${k}`),
  );
  return (
    <div className="need-box ticket-question">
      <h3>This ticket waits for you</h3>
      <Reply
        draft={draft}
        label="Answer in your own words"
        send="Send answer"
        kind="main"
        onSend={(body) => send("POST", `/tickets/${t.key}/answer`, body, ["state", "tickets"])}
      />
    </div>
  );
}

type Layout = "panel" | "page";

interface ViewProps {
  detail: TicketDetail;
  product: ProductDetail | null;
  state: State;
  layout: Layout;
}

function TicketView({ detail, product, state, layout }: ViewProps) {
  const { ticket: t } = detail;
  const edits = useEdits(t);
  const top = useRef<HTMLDivElement>(null);
  // The panel stays when another ticket opens in it, and that one begins at its top.
  useEffect(() => {
    top.current?.closest(".panel")?.scrollTo({ top: 0, behavior: "instant" });
  }, []);
  const own = state.products.some((p) => p.id === t.product_id && p.itself);
  const waiting = t.status === "needs_you" && detail.question === null;
  // Asked in script, not only in CSS: the details move in the document, so the keyboard follows what is on screen.
  const beside = useBeside() && layout === "page";
  const fields = <Fields ticket={t} product={product} products={state.products} edits={edits} />;
  return (
    <div className="ticket" key={edits.round} ref={top}>
      <div className="ticket-main">
        {layout === "panel" && product !== null && (
          <p className="soft small">
            In{" "}
            <Link go={go} href={`/products/${product.product.key}`}>
              {product.product.name}
            </Link>
          </p>
        )}
        <div className="ticket-title">
          <EditableText label="Title" value={t.title} version={t.version} onSave={(title, version) => edits.save({ title }, version)} />
        </div>
        <ConflictNote ticket={t} edits={edits} />
        {detail.question !== null && (
          <div className="need-box ticket-question">
            <QuestionView key={detail.question.id} question={detail.question} source={false} />
          </div>
        )}
        {waiting && <Waiting key={`waiting-${t.id}`} ticket={t} />}
        <TicketWork ticket={t} usual={state.usual} detailed />
        {t.status !== "done" && t.waits_for.length > 0 && <p className="stuck">Waits for {listed(t.waits_for)}.</p>}
        {t.cannot_start && <p className="stuck">{CANNOT_START}</p>}
        {!beside && fields}
        <Outcome ticket={t} measured={detail.measured} product={product} own={own} />
        <div className="ticket-body">
          <EditableText long label="Description" value={t.body} version={t.version} onSave={(body, version) => edits.save({ body }, version)} />
        </div>
        <Criteria ticket={t} edits={edits} />
        <Children tickets={detail.children} />
        <Comments
          key={t.id}
          ticket={t}
          comments={detail.comments}
          files={detail.attachments}
          main={detail.question === null && !waiting && edits.conflict.kind === "none"}
        />
      </div>
      <div className="ticket-side">
        {beside && fields}
        <Links ticketKey={t.key} links={detail.links} />
        <Files ticketKey={t.key} files={detail.attachments} />
        <Attempts attempts={detail.attempts} files={detail.attachments} own={own} />
        <History events={detail.events} />
      </div>
    </div>
  );
}

export function LoadedTicket({ ticketKey, state, layout }: { ticketKey: string; state: State; layout: Layout }) {
  const loaded = useQuery<TicketDetail>(`/tickets/${encodeURIComponent(ticketKey)}`);
  // A number the ticket had before leads to it: the address then takes the one it has now.
  const now = dataOf(loaded)?.ticket.key ?? ticketKey;
  // While the new address loads, the ticket stays: built anew, it would lose what is typed into it.
  const last = useRef(dataOf(loaded));
  last.current = dataOf(loaded) ?? last.current;
  const stays = loaded.kind === "loading" && last.current?.ticket.key === ticketKey ? last.current : null;
  const address = useAddress();
  useEffect(() => {
    if (now === ticketKey) return;
    // Asked anew, or two answers from before a move could send each other back and forth.
    forget(`/tickets/${encodeURIComponent(now)}`);
    go(layout === "page" ? `/ticket/${now}` : withQuery(address, { ticket: now }), "replace");
  }, [now, ticketKey, layout, address]);
  const product = dataOf(useQuery<ProductDetail>(`/products/${encodeURIComponent(now.replace(/-\d+$/, ""))}`));
  return (
    <When {...(stays === null ? fetched(loaded) : { data: stays, error: null })} rows={10} height={48}>
      {(detail) => <TicketView key={detail.ticket.id} detail={detail} product={product} state={state} layout={layout} />}
    </When>
  );
}
