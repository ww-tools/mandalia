import { useSyncExternalStore } from "react";
import { Button, EditableText, Link, toast, When } from "../../../../vendor/petal/ui";
import type { ProductDetail, State, TicketDetail } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { dataOf, fetched, send, useQuery } from "../../data/cache.ts";
import { go } from "../../data/url.ts";
import { QuestionView } from "../../parts/QuestionView.tsx";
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
import { useEdits } from "./useEdits.ts";

/** Of a change to mandalia itself: the version that brings it. It is in use only once that one is installed. */
function arrival(t: Ticket, product: ProductDetail): string {
  const version = product.releases.find((r) => r.id === t.release_id);
  return version === undefined || version.released_at === null ? "Comes with the next version of mandalia" : `Came with mandalia ${version.name}`;
}

/** What the finished ticket changed, and the way back. `own` is a ticket of mandalia itself. */
function Outcome({ ticket: t, product, own }: { ticket: Ticket; product: ProductDetail | null; own: boolean }) {
  const undo = async (): Promise<void> => {
    const made = await send<Ticket>("POST", `/tickets/${t.key}/undo`, undefined, ["tickets"]);
    toast(`${made.key} will take this change back.`);
  };
  // A change that needed nothing merged, such as a newer library, is finished all the same.
  const changed = t.merged_commit !== null || (t.resolution === "done" && t.plain_summary !== null);
  if (t.plain_summary === null && t.merged_commit === null) return null;
  return (
    <section className="outcome">
      <h2>What changed</h2>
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

type Layout = "panel" | "page";

/** The width from which the full page has two columns (`ticket.css`). */
const TWO_COLUMNS = matchMedia("(min-width: 900px)");

function follow(changed: () => void): () => void {
  TWO_COLUMNS.addEventListener("change", changed);
  return () => TWO_COLUMNS.removeEventListener("change", changed);
}

interface ViewProps {
  detail: TicketDetail;
  product: ProductDetail | null;
  state: State;
  layout: Layout;
}

function TicketView({ detail, product, state, layout }: ViewProps) {
  const { ticket: t } = detail;
  const edits = useEdits(t);
  const own = state.products.some((p) => p.id === t.product_id && p.itself);
  // Asked in script, not only in CSS: the details move in the document, so the keyboard follows what is on screen.
  const beside = useSyncExternalStore(follow, () => TWO_COLUMNS.matches) && layout === "page";
  const fields = <Fields ticket={t} product={product} edits={edits} />;
  return (
    <div className="ticket" key={edits.round}>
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
            <QuestionView question={detail.question} source={false} />
          </div>
        )}
        <TicketWork ticket={t} usual={state.usual} detailed />
        {t.status !== "done" && t.waits_for.length > 0 && <p className="stuck">Waits for {listed(t.waits_for)}.</p>}
        {t.cannot_start && <p className="stuck">{CANNOT_START}</p>}
        {!beside && fields}
        <Outcome ticket={t} product={product} own={own} />
        <div className="ticket-body">
          <EditableText long label="Description" value={t.body} version={t.version} onSave={(body, version) => edits.save({ body }, version)} />
        </div>
        <Criteria ticket={t} edits={edits} />
        <Children tickets={detail.children} />
        <Comments ticketKey={t.key} comments={detail.comments} main={detail.question === null && edits.conflict.kind === "none"} />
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
  const product = dataOf(useQuery<ProductDetail>(`/products/${encodeURIComponent(ticketKey.replace(/-\d+$/, ""))}`));
  return (
    <When {...fetched(loaded)} rows={10} height={48}>
      {(detail) => <TicketView detail={detail} product={product} state={state} layout={layout} />}
    </When>
  );
}
