import { useState } from "react";
import type { RuleRow } from "../../api/types/RuleRow.ts";
import { send, useQuery } from "../../data/cache.ts";
import { Button } from "../../ui/Button.tsx";
import { collapsing } from "../../ui/collapse.ts";
import { Section } from "../../ui/Section.tsx";
import { Skeleton, When } from "../../ui/Waiting.tsx";
import { RuleForm } from "./RuleForm.tsx";
import { ruleSentence } from "./ruleWords.ts";

type Editing = { kind: "none" } | { kind: "new" } | { kind: "one"; row: RuleRow };

function RuleLine({ row, onEdit }: { row: RuleRow; onEdit: () => void }) {
  return (
    <li className="schedule">
      <div>
        <p>
          {row.name}
          {!row.enabled && <span className="soft">, turned off</span>}
        </p>
        <p className="soft small">{ruleSentence(row.rule)}</p>
      </div>
      <span className="across">
        <Button kind="bare" label={`Change ${row.name}`} onPress={onEdit}>
          Change
        </Button>
        <Button
          kind="bare"
          label={`Remove ${row.name}`}
          onPress={(button) => collapsing(button, () => send("DELETE", `/rules/${row.id}`, undefined, ["state"]))}>
          Remove
        </Button>
        <Button label={`Turn ${row.name} ${row.enabled ? "off" : "on"}`} onPress={() => send("POST", "/rules", { ...row, enabled: !row.enabled }, ["state"])}>
          {row.enabled ? "Turn off" : "Turn on"}
        </Button>
      </span>
    </li>
  );
}

export function RuleSettings() {
  const loaded = useQuery<RuleRow[]>("/rules");
  const [editing, setEditing] = useState<Editing>({ kind: "none" });
  const close = (): void => setEditing({ kind: "none" });
  return (
    <Section name="Automatic rules">
      <When of={loaded} meanwhile={<Skeleton rows={3} height={64} />}>
        {(rules) => (
          <ul className="ruled">
            {rules.length === 0 && <li className="soft gone">None yet. A rule changes tickets for you.</li>}
            {rules.map((r) =>
              editing.kind === "one" && editing.row.id === r.id ? (
                <li key={r.id}>
                  <RuleForm row={r} onClose={close} />
                </li>
              ) : (
                <RuleLine key={r.id} row={r} onEdit={() => setEditing({ kind: "one", row: r })} />
              ),
            )}
          </ul>
        )}
      </When>
      {editing.kind === "new" ? (
        <RuleForm row={null} onClose={close} />
      ) : (
        <p>
          <Button kind="main" onPress={() => setEditing({ kind: "new" })}>
            Add a rule
          </Button>
        </p>
      )}
    </Section>
  );
}
