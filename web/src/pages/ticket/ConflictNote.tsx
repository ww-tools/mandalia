import type { Change } from "../../api/shapes.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { Button } from "../../ui/Button.tsx";
import type { Edits } from "./useEdits.ts";

const TEXTS = [
  ["title", "The title"],
  ["body", "The description"],
] as const;

function Differences({ mine, now }: { mine: Change; now: Ticket }) {
  return TEXTS.filter(([field]) => mine[field] !== undefined && mine[field] !== now[field]).map(([field, name]) => (
    <p key={field}>
      {name} is now “{now[field]}”. You wrote “{mine[field]}”.
    </p>
  ));
}

/** The ticket moved on under the person's hands. Nothing they wrote is lost, and nothing is overwritten unseen. */
export function ConflictNote({ ticket, edits }: { ticket: Ticket; edits: Edits }) {
  if (edits.conflict.kind === "none") return null;
  return (
    <div className="need-box on-need conflict" role="alert">
      <p>
        <strong>This ticket changed while you were editing it, so your change is not saved yet.</strong>
      </p>
      <Differences mine={edits.conflict.mine} now={ticket} />
      <div className="across">
        <Button kind="main" onPress={edits.useMine}>
          Use my change
        </Button>
        <Button onPress={edits.keepTheirs}>Keep it as it is now</Button>
      </div>
    </div>
  );
}
