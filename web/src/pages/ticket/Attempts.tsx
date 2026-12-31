import { useState } from "react";
import { Button } from "../../../../vendor/petal/ui";
import { text } from "../../api/client.ts";
import type { Attachment } from "../../api/types/Attachment.ts";
import type { Attempt } from "../../api/types/Attempt.ts";
import { duration, stopwatch, useNow } from "../../words/time.ts";
import { count, MODEL, OUTCOME, STEP, STEP_DONE } from "../../words/words.ts";
import { Pictures } from "./Pictures.tsx";

function RunningFor({ since }: { since: string }) {
  return <span className="figures">{stopwatch(useNow() - new Date(since).getTime())}</span>;
}

function took(a: Attempt): string {
  return a.finished_at === null ? "" : duration(new Date(a.finished_at).getTime() - new Date(a.started_at).getTime());
}

/** A review that ran out of time or did not show what it saw must not read as if the work was wrong. */
function ended(a: Attempt): string | null {
  if (a.outcome === null || a.outcome === "ok") return null;
  if (a.kind === "review" && a.fingerprint?.startsWith("time:")) return "It ran out of time.";
  if (a.kind === "review" && a.fingerprint?.startsWith("pictures:")) return "It did not show what it saw.";
  // A tool that does not exist goes back to the builder the way a clash does, and is none.
  if (a.outcome === "conflict" && a.fingerprint?.startsWith("tools:")) return "It names a tool that does not exist, so it goes back to be changed.";
  return OUTCOME[a.outcome];
}

/** Of mandalia itself, a new version is only tried: the one in use stays until the next is installed. */
function named(a: Attempt, own: boolean): string {
  if (own && a.kind === "release") return a.state === "running" ? "Trying that it starts" : "Tried that it starts";
  return a.state === "running" ? STEP[a.kind] : STEP_DONE[a.kind];
}

function Step({ attempt: a, pictures, own }: { attempt: Attempt; pictures: readonly Attachment[]; own: boolean }) {
  const [log, setLog] = useState<string | null>(null);
  const show = async (): Promise<void> => setLog(log === null ? await text(`/attempts/${a.id}/log`) : null);
  return (
    <li className="step">
      <p>
        {named(a, own)}
        {a.model !== null && ` with ${MODEL[a.model]}`}
        {a.helpers > 0 && ` and ${count(a.helpers, "helper")}`}, {a.state === "running" ? <RunningFor since={a.started_at} /> : took(a)}
      </p>
      {ended(a) !== null && <p className="small stuck">{ended(a)}</p>}
      {a.detail !== null && a.outcome !== "ok" && <p className="small soft">{a.detail}</p>}
      {a.findings !== null && a.findings.length > 0 && (
        <ul className="small findings">
          {a.findings.map((f) => (
            <li key={f.claim}>
              {f.claim}
              {f.blocking ? "" : " This did not hold it up."}
            </li>
          ))}
        </ul>
      )}
      <Pictures pictures={pictures} />
      <Button kind="bare" onPress={show}>
        {log === null ? "Show the full record" : "Hide the full record"}
      </Button>
      {log !== null && <pre className="log">{log === "" ? "It is empty." : log}</pre>}
    </li>
  );
}

/** Folded: most people never need it. */
export function Attempts({ attempts, files, own }: { attempts: readonly Attempt[]; files: readonly Attachment[]; own: boolean }) {
  if (attempts.length === 0) return null;
  return (
    <details className="attempts">
      <summary>
        <h2>How it was made</h2>
      </summary>
      <ol className="ruled">
        {attempts.map((a) => (
          <Step key={a.id} attempt={a} own={own} pictures={files.filter((f) => f.added_by === "review" && f.attempt_id === a.id)} />
        ))}
      </ol>
    </details>
  );
}
