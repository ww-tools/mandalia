import { Link } from "../../../../vendor/petal/ui";
import type { ProductDetail, Usual } from "../../api/shapes.ts";
import type { MilestoneRow } from "../../api/types/MilestoneRow.ts";
import type { ProductCard } from "../../api/types/ProductCard.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { dataOf, useQuery } from "../../data/cache.ts";
import { go } from "../../data/url.ts";
import { RunButtons, RunLine } from "../../parts/ProductRun.tsx";
import { Section } from "../../parts/Section.tsx";
import { TicketWork } from "../../parts/TicketWork.tsx";
import { day } from "../../words/time.ts";
import { count, noFitThere, versionLabel } from "../../words/words.ts";

/** The unfinished milestone with the nearest day; one without a day comes after those with one. */
function nextOf(milestones: readonly MilestoneRow[]): MilestoneRow | undefined {
  const today = new Date().toISOString().slice(0, 10);
  const when = (m: MilestoneRow) => m.due_on ?? "9999";
  return milestones
    .filter((m) => m.open > 0 || (m.done === 0 && when(m) >= today))
    .sort((a, b) => when(a).localeCompare(when(b)) || a.position - b.position)[0];
}

function Next({ product: p, milestones }: { product: ProductCard; milestones: readonly MilestoneRow[] }) {
  const next = nextOf(milestones);
  const to = `/products/${p.key}/milestones`;
  return (
    <Section name="Next milestone">
      {next === undefined ? (
        <p className="soft">
          <Link go={go} href={to}>
            {milestones.length === 0 ? "No milestones yet" : "No milestone is waiting"}
          </Link>
        </p>
      ) : (
        <p>
          <Link go={go} href={to}>
            {next.name}
          </Link>
          <span className="soft figures">
            {next.due_on === null ? ", no date yet" : `, due ${day(next.due_on)}`}
            {next.done + next.open > 0 && `. ${next.done} of ${next.done + next.open} finished`}
          </span>
        </p>
      )}
    </Section>
  );
}

function Progress({ product: p }: { product: ProductCard }) {
  const all = p.done + p.open;
  return (
    <Section name="How much is finished">
      {all === 0 ? (
        <p className="soft">No tickets yet.</p>
      ) : (
        <>
          <p className="figures">
            <Link go={go} href={`/list?product=${p.key}`}>
              {p.done} of {count(all, "ticket")} finished
            </Link>
          </p>
          <div className="progress-line" aria-hidden="true">
            <span style={{ width: `${(p.done / all) * 100}%` }} />
          </div>
        </>
      )}
    </Section>
  );
}

function Now({ product: p, usual }: { product: ProductCard; usual: Usual }) {
  const tickets = dataOf(useQuery<Ticket[]>(`/tickets?product=${p.key}&status=in_progress,in_review`));
  const work = tickets?.filter((t) => t.working_on !== null) ?? [];
  return (
    <Section name="Being built now">
      {work.map((t) => (
        <TicketWork key={t.id} ticket={t} usual={usual} named />
      ))}
      {tickets !== null && work.length === 0 && (
        <p className="soft">
          <Link go={go} href={`/board?product=${p.key}`}>
            Nothing right now
          </Link>
        </p>
      )}
    </Section>
  );
}

function Last({ product: p }: { product: ProductCard }) {
  const tickets = dataOf(useQuery<Ticket[]>(`/tickets?product=${p.key}&status=done`));
  const last = tickets
    ?.filter((t) => t.resolution === "done" && t.type !== "epic")
    .sort((a, b) => (b.closed_at ?? "").localeCompare(a.closed_at ?? ""))
    .slice(0, 3);
  return (
    <Section name="Finished last">
      {last?.length === 0 && <p className="soft">Nothing yet.</p>}
      <ul aria-label="Finished last">
        {last?.map((t) => (
          <li key={t.id}>
            <Link go={go} href={`/ticket/${t.key}`}>
              {t.title}
            </Link>
            {t.closed_at !== null && <span className="soft small figures"> {day(t.closed_at)}</span>}
          </li>
        ))}
      </ul>
    </Section>
  );
}

/** What the product is, and how it stands. Each line leads to its place. */
export function Overview({ product: p, detail, usual }: { product: ProductCard; detail: ProductDetail; usual: Usual }) {
  return (
    <div>
      <div className="product-lead">
        {p.idea !== "" && <p className="product-idea">{p.idea}</p>}
        <div className="across">
          <RunLine product={p} />
          <span className="across">
            <RunButtons product={p} />
          </span>
        </div>
        {p.plan_id !== null && (
          <p>
            <Link go={go} href={`/plan/${p.plan_id}`} className="needs">
              {p.plan_state === "draft" ? "A plan is ready for you to read" : "See the plan"}
            </Link>
          </p>
        )}
        {p.needs_you > 0 && (
          <p>
            <Link go={go} href="/" className="needs">
              {p.needs_you === 1 ? "One question for you" : `${p.needs_you} questions for you`}
            </Link>
          </p>
        )}
        {p.folder_note !== null && <p className="stuck">{p.folder_note}</p>}
        {p.github && noFitThere(p.github_note) && (
          <p className="stuck">
            <Link go={go} href={`/products/${p.key}/how-it-runs`}>
              {p.github_note}
            </Link>
          </p>
        )}
      </div>
      <Section name="Version">
        <p className="figures">
          <Link go={go} href={`/products/${p.key}/releases`}>
            {p.version === null ? "No version yet" : versionLabel(p.version, p.later)}
          </Link>
        </p>
      </Section>
      <Progress product={p} />
      <Next product={p} milestones={detail.milestones} />
      <Now product={p} usual={usual} />
      <Last product={p} />
    </div>
  );
}
