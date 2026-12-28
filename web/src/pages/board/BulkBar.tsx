import { Button, Select } from "../../../../vendor/petal/ui";
import type { Change } from "../../api/shapes.ts";
import type { Assignee } from "../../api/types/Assignee.ts";
import type { Priority } from "../../api/types/Priority.ts";
import { bulk } from "../../data/tickets.ts";
import { count, only, PRIORITY, STATUS, WHO } from "../../words/words.ts";

/** Changes every chosen ticket at once. It lies over the foot of the page, so the table does not jump. */
export function BulkBar({ chosen, onClear }: { chosen: readonly string[]; onClear: () => void }) {
  if (chosen.length === 0) return null;
  const change = (edit: Change): void => void bulk(chosen, { edit });
  return (
    <fieldset className="bulk unnamed" aria-label="Change the chosen tickets">
      <p>
        <strong className="figures">{count(chosen.length, "ticket")} chosen</strong>
      </p>
      <Select
        label="Set priority"
        words={PRIORITY}
        value={"" as Priority | ""}
        empty="Set priority"
        onChoose={(priority) => priority !== "" && change({ priority })}
      />
      <Select
        label="Move to"
        words={only(STATUS, ["backlog", "todo", "done"])}
        value=""
        empty="Move to"
        onChoose={(move) => move !== "" && void bulk(chosen, { move })}
      />
      <Select label="Give to" words={WHO} value={"" as Assignee | ""} empty="Give to" onChoose={(assignee) => assignee !== "" && change({ assignee })} />
      <Button kind="bare" onPress={onClear}>
        Choose none
      </Button>
    </fieldset>
  );
}
