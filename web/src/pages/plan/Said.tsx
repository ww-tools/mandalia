import { Link } from "../../../../vendor/petal/ui";
import type { PlanDetail } from "../../api/shapes.ts";
import type { InterviewItem } from "../../api/types/InterviewItem.ts";
import { go } from "../../data/url.ts";

function Answer({ item, back }: { item: InterviewItem; back: boolean }) {
  return (
    <li>
      <p className="small soft">{item.ask.text}</p>
      <p>
        {item.answer}
        {back && (
          <>
            {" "}
            <Link go={go} href={`?question=${item.id}`} className="small" aria-label={`Change the answer to ${item.ask.text}`}>
              Change
            </Link>
          </>
        )}
      </p>
    </li>
  );
}

/** The person's own words so far, beside whatever is asked next. */
export function Said({ detail, openRound = null }: { detail: PlanDetail; openRound?: number | null }) {
  const { plan, items } = detail;
  return (
    <aside className="said" aria-label="What you have said">
      <h2>What you have said</h2>
      <ul className="ruled">
        <li>
          <p>{plan.request}</p>
        </li>
        {items
          .filter((i) => i.answer !== null)
          .map((i) => (
            <Answer key={i.id} item={i} back={i.round === openRound} />
          ))}
        {plan.notes.map((note) => (
          <li key={note}>
            <p className="small soft">You asked for a change</p>
            <p>{note}</p>
          </li>
        ))}
      </ul>
    </aside>
  );
}
