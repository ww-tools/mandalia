import { type ReactNode, useState } from "react";
import { Working } from "../../../../vendor/petal/ui";
import type { PlanDetail, Usual } from "../../api/shapes.ts";
import { Peony } from "../../mark/Peony.tsx";
import { seconds, usualFor } from "../../parts/TicketWork.tsx";
import { STEP } from "../../words/words.ts";

/** Shown while Claude works on the plan. The page moves on by itself. */
export function Thinking({ detail, usual, words, children }: { detail: PlanDetail; usual: Usual; words: string; children: ReactNode }) {
  const [opened] = useState(() => new Date().toISOString());
  const running = detail.attempts.find((a) => a.state === "running");
  return (
    <>
      <div className="thinking">
        <Peony size={190} opening />
        <div className="stack">
          <h1>{words}</h1>
          {running === undefined ? (
            <Working what="Waiting for its turn" since={Date.parse(opened)} />
          ) : (
            <Working
              what={STEP[running.kind]}
              since={Date.parse(running.started_at)}
              usual={seconds(usualFor(running.kind, usual))}
              detail={running.progress}
            />
          )}
          <p>You can leave this page.</p>
        </div>
      </div>
      {children}
    </>
  );
}
