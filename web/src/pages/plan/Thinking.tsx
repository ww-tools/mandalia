import { type ReactNode, useState } from "react";
import type { PlanDetail, Usual } from "../../api/shapes.ts";
import { Peony } from "../../mark/Peony.tsx";
import { usualFor } from "../../ui/TicketWork.tsx";
import { Working } from "../../ui/Working.tsx";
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
            <Working step="Waiting for its turn" since={opened} />
          ) : (
            <Working step={STEP[running.kind]} since={running.started_at} usual={usualFor(running.kind, usual)} detail={running.progress} />
          )}
          <p>You can leave this page. It says on Home when there is something for you to read or answer.</p>
        </div>
      </div>
      {children}
    </>
  );
}
