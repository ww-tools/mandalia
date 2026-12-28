import { Link, Working } from "../../../vendor/petal/ui";
import type { Usual } from "../api/shapes.ts";
import type { StepKind } from "../api/types/StepKind.ts";
import type { Ticket } from "../api/types/Ticket.ts";
import { go } from "../data/url.ts";
import { MODEL, STEP } from "../words/words.ts";

/** The steps that are measured. The others are too short or too rare to say what is usual. */
const MEASURED: Partial<Record<StepKind, keyof Usual>> = { plan: "plan", build: "build", check: "check", review: "review" };

export function usualFor(step: StepKind, usual: Usual): number | null {
  const measured = MEASURED[step];
  return measured === undefined ? null : usual[measured];
}

/** `Working` counts in seconds, mandalia in minutes. */
export function seconds(minutes: number | null): number | undefined {
  return minutes === null ? undefined : minutes * 60;
}

/** What is happening to a ticket now. Nothing at all when nobody is working on it. */
export function TicketWork({ ticket: t, usual, named = false, detailed = false }: { ticket: Ticket; usual: Usual; named?: boolean; detailed?: boolean }) {
  if (t.working_on === null || t.working_since === null) return null;
  const step = t.working_model === null ? STEP[t.working_on] : `${STEP[t.working_on]} with ${MODEL[t.working_model]}`;
  return (
    <div>
      {named && (
        <p>
          <Link go={go} href={`/ticket/${t.key}`}>
            {t.title}
          </Link>
        </p>
      )}
      <Working what={step} since={Date.parse(t.working_since)} usual={seconds(usualFor(t.working_on, usual))} detail={detailed ? t.progress : null} />
    </div>
  );
}
