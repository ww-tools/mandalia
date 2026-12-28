import type { ProductDetail, State, TicketDetail } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { dataOf, send, useQuery } from "../../data/cache.ts";
import { say } from "../../data/notice.ts";
import { Button } from "../../ui/Button.tsx";
import { EditableText } from "../../ui/EditableText.tsx";
import { Link } from "../../ui/Link.tsx";
import { QuestionView } from "../../ui/QuestionView.tsx";
import { TicketWork } from "../../ui/TicketWork.tsx";
import { Skeleton, When } from "../../ui/Waiting.tsx";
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

/** What the finished ticket changed, and the way back. */
function Outcome({ ticket: t }: { ticket: Ticket }) {
  const undo = async (): Promise<void> => {
    const made = await send<Ticket>("POST", `/tickets/${t.key}/undo`, undefined, ["tickets"]);
    say(`${made.key} will take this change back.`);
  };
  if (t.plain_summary === null && t.merged_commit === null) return null;
  return (
    <section className="outcome">
      <h2>What changed</h2>
      <p>{t.plain_summary ?? "The change is in the product."}</p>
      {t.merged_commit !== null && (
        <p>
          <Button onPress={undo}>Undo this change</Button>
        </p>
      )}
    </section>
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
  const fields = <Fields ticket={t} product={product} edits={edits} />;
  return (
    <div className="ticket" key={edits.round}>
      <div className="ticket-main">
        {layout === "panel" && product !== null && (
          <p className="soft small">
            In <Link to={`/products/${product.product.key}`}>{product.product.name}</Link>
          </p>
        )}
        <EditableText
          single
          className="ticket-title"
          label="Title"
          value={t.title}
          version={t.version}
          onSave={(title, version) => edits.save({ title }, version)}
        />
        <ConflictNote ticket={t} edits={edits} />
        {detail.question !== null && (
          <div className="need-box ticket-question">
            <QuestionView question={detail.question} source={false} />
          </div>
        )}
        <TicketWork ticket={t} usual={state.usual} detailed />
        {t.status !== "done" && t.waits_for.length > 0 && <p className="stuck">Waits for {listed(t.waits_for)}.</p>}
        {t.cannot_start && <p className="stuck">{CANNOT_START}</p>}
        <Outcome ticket={t} />
        <EditableText
          className="ticket-body"
          label="Description"
          placeholder="Describe it in your own words"
          value={t.body}
          version={t.version}
          onSave={(body, version) => edits.save({ body }, version)}
        />
        {layout === "panel" && fields}
        <Criteria ticket={t} edits={edits} />
        <Children tickets={detail.children} />
        <Comments ticketKey={t.key} comments={detail.comments} main={detail.question === null && edits.conflict.kind === "none"} />
      </div>
      <div className="ticket-side">
        {layout === "page" && fields}
        <Links ticketKey={t.key} links={detail.links} />
        <Files ticketKey={t.key} files={detail.attachments} />
        <Attempts attempts={detail.attempts} files={detail.attachments} />
        <History events={detail.events} />
      </div>
    </div>
  );
}

export function LoadedTicket({ ticketKey, state, layout }: { ticketKey: string; state: State; layout: Layout }) {
  const loaded = useQuery<TicketDetail>(`/tickets/${encodeURIComponent(ticketKey)}`);
  const product = dataOf(useQuery<ProductDetail>(`/products/${encodeURIComponent(ticketKey.replace(/-\d+$/, ""))}`));
  return (
    <When of={loaded} meanwhile={<Skeleton rows={10} height={48} />}>
      {(detail) => <TicketView detail={detail} product={product} state={state} layout={layout} />}
    </When>
  );
}
