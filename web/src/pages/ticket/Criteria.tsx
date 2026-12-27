import { useState } from "react";
import type { Criterion } from "../../api/types/Criterion.ts";
import type { CriterionKind } from "../../api/types/CriterionKind.ts";
import type { Ticket } from "../../api/types/Ticket.ts";
import { Button } from "../../ui/Button.tsx";
import { collapsing } from "../../ui/collapse.ts";
import { EditableText } from "../../ui/EditableText.tsx";
import { Form } from "../../ui/Form.tsx";
import { Help } from "../../ui/Help.tsx";
import { Select } from "../../ui/Select.tsx";
import { CRITERION } from "../../words/words.ts";
import type { Edits } from "./useEdits.ts";

function runs(kind: CriterionKind): boolean {
  return kind === "command" || kind === "test";
}

function AddCriterion({ onAdd }: { onAdd: (c: Criterion) => Promise<boolean> }) {
  const [text, setText] = useState("");
  const [kind, setKind] = useState<CriterionKind>("screen");
  const [run, setRun] = useState("");
  const add = async (): Promise<void> => {
    if (text.trim() === "") return;
    if (await onAdd({ kind, text: text.trim(), run: runs(kind) ? run.trim() : null })) {
      setText("");
      setRun("");
    }
  };
  return (
    <Form className="add-row" onSend={add}>
      <input
        className="field"
        aria-label="Another thing that must be true"
        placeholder="Another thing that must be true"
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
      <Select label="How it is checked" words={CRITERION} value={kind} onChoose={setKind} />
      {runs(kind) && (
        <input
          className="field"
          aria-label="What is run to check it"
          placeholder={kind === "test" ? "Exact name of the test" : "The command"}
          value={run}
          onChange={(event) => setRun(event.target.value)}
        />
      )}
      <button type="submit" className="button">
        Add condition
      </button>
    </Form>
  );
}

/** What must be true before the ticket counts as finished. */
export function Criteria({ ticket: t, edits }: { ticket: Ticket; edits: Edits }) {
  const [adding, setAdding] = useState(false);
  const replace = (at: number, changed: Criterion): Criterion[] => t.criteria.map((c, i) => (i === at ? changed : c));
  return (
    <section>
      <div className="head">
        <h2>
          Finished when{" "}
          <Help about="finished when">
            Claude checks each of these before a ticket is finished. Something to see on screen is tried in the running product, and a matter of taste is judged
            by reading.
          </Help>
        </h2>
        {!adding && (
          <Button kind="bare" onPress={() => setAdding(true)}>
            Add a condition
          </Button>
        )}
      </div>
      <ul className="ruled">
        {t.criteria.map((c, i) => (
          <li key={`${String(i)} ${c.text}`} className="criterion">
            <EditableText
              single
              label={`Condition ${i + 1}`}
              value={c.text}
              version={t.version}
              onSave={(text, version) => edits.save({ criteria: replace(i, { ...c, text }) }, version)}
            />
            <Button
              kind="bare"
              label={`Remove: ${c.text}`}
              onPress={(button) => collapsing(button, () => edits.save({ criteria: t.criteria.filter((_, at) => at !== i) }))}>
              Remove
            </Button>
            {c.run !== null && (
              <code className="criterion-run">
                <EditableText
                  single
                  label={`What is run for condition ${i + 1}`}
                  value={c.run}
                  version={t.version}
                  onSave={(run, version) => edits.save({ criteria: replace(i, { ...c, run }) }, version)}
                />
              </code>
            )}
          </li>
        ))}
      </ul>
      {adding && <AddCriterion onAdd={(c) => edits.save({ criteria: [...t.criteria, c] })} />}
    </section>
  );
}
