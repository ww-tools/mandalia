import type { Change } from "../../api/shapes.ts";
import { bulk } from "../../data/tickets.ts";
import { Button } from "../../ui/Button.tsx";
import { Select } from "../../ui/Select.tsx";
import { count, PRIORITY, STATUS, WHO } from "../../words/words.ts";

/** Changes every chosen ticket at once. It keeps its place when nothing is chosen, so the table does not jump. */
export function BulkBar({ total, chosen, onClear }: { total: number; chosen: readonly string[]; onClear: () => void }) {
  if (chosen.length === 0)
    return (
      <div className="bulk">
        <p className="soft">{count(total, "ticket")}</p>
      </div>
    );
  const change = (edit: Change): void => void bulk(chosen, { edit });
  return (
    <fieldset className="bulk on" aria-label="Change the chosen tickets">
      <p>
        <strong>{count(chosen.length, "ticket")} chosen</strong>
      </p>
      <Select label="Set priority" words={PRIORITY} value="" empty="Set priority" onChoose={(priority) => change({ priority })} />
      <Select label="Move to" words={STATUS} value="" empty="Move to" only={["backlog", "todo", "done"]} onChoose={(move) => void bulk(chosen, { move })} />
      <Select label="Give to" words={WHO} value="" empty="Give to" onChoose={(assignee) => change({ assignee })} />
      <Button kind="bare" onPress={onClear}>
        Choose none
      </Button>
    </fieldset>
  );
}
