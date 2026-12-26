import { useState } from "react";
import type { Action } from "../../api/types/Action.ts";
import type { Rule } from "../../api/types/Rule.ts";
import type { RuleRow } from "../../api/types/RuleRow.ts";
import type { Trigger } from "../../api/types/Trigger.ts";
import { attempt, send } from "../../data/cache.ts";
import { Button } from "../../ui/Button.tsx";
import { Form } from "../../ui/Form.tsx";
import { Select } from "../../ui/Select.tsx";
import { PRIORITY, STATUS, TYPE } from "../../words/words.ts";
import { ACTION, TRIGGER } from "./ruleWords.ts";

const START: Rule = { trigger: { on: "created" }, only_types: [], actions: [{ do: "set_priority", priority: "high" }] };

function newTrigger(on: Trigger["on"]): Trigger {
  switch (on) {
    case "created":
    case "due_passed":
      return { on };
    case "status_changed":
      return { on, to: "needs_you" };
    case "label_added":
      return { on, label: "" };
  }
}

function newAction(what: Action["do"]): Action {
  switch (what) {
    case "set_priority":
      return { do: what, priority: "high" };
    case "add_label":
      return { do: what, label: "" };
    case "add_comment":
      return { do: what, body: "" };
  }
}

function TriggerFields({ trigger: t, onChange }: { trigger: Trigger; onChange: (t: Trigger) => void }) {
  return (
    <>
      <span>When</span>
      <Select label="When" words={TRIGGER} value={t.on} onChoose={(on) => onChange(newTrigger(on))} />
      {t.on === "status_changed" && <Select label="Status" words={STATUS} value={t.to} onChoose={(to) => onChange({ ...t, to })} />}
      {t.on === "label_added" && (
        <input className="field" aria-label="Label" value={t.label} onChange={(event) => onChange({ ...t, label: event.target.value })} />
      )}
    </>
  );
}

function ActionFields({ action: a, onChange }: { action: Action; onChange: (a: Action) => void }) {
  return (
    <>
      <Select label="What to do" words={ACTION} value={a.do} onChoose={(what) => onChange(newAction(what))} />
      {a.do === "set_priority" && <Select label="Priority" words={PRIORITY} value={a.priority} onChoose={(priority) => onChange({ ...a, priority })} />}
      {a.do === "add_label" && (
        <input className="field" aria-label="Label to add" value={a.label} onChange={(event) => onChange({ ...a, label: event.target.value })} />
      )}
      {a.do === "add_comment" && (
        <input className="field" aria-label="Comment to write" value={a.body} onChange={(event) => onChange({ ...a, body: event.target.value })} />
      )}
    </>
  );
}

/** A rule is put together as the sentence it will be read as. */
export function RuleForm({ row, onClose }: { row: RuleRow | null; onClose: () => void }) {
  const [name, setName] = useState(row?.name ?? "");
  const [rule, setRule] = useState<Rule>(row?.rule ?? START);
  const save = async (): Promise<void> => {
    const body = { ...(row === null ? {} : { id: row.id }), name, rule, enabled: row?.enabled ?? true };
    if ((await attempt(send("POST", "/rules", body, ["state"]))) !== null) onClose();
  };
  const setAction = (at: number, action: Action): void => setRule({ ...rule, actions: rule.actions.map((a, i) => (i === at ? action : a)) });
  return (
    <Form className="rule-form stack" onSend={save}>
      <input
        className="field"
        autoFocus
        aria-label="Name of the rule"
        placeholder="Name of the rule"
        value={name}
        onChange={(event) => setName(event.target.value)}
      />
      <div className="rule-line">
        <TriggerFields trigger={rule.trigger} onChange={(trigger) => setRule({ ...rule, trigger })} />
        <span>for</span>
        <Select
          label="Kind of ticket"
          words={TYPE}
          value={rule.only_types[0] ?? ""}
          empty="every kind"
          onChoose={(t) => setRule({ ...rule, only_types: [t] })}
          onClear={() => setRule({ ...rule, only_types: [] })}
        />
      </div>
      {rule.actions.map((a, i) => (
        <div key={String(i)} className="rule-line">
          <span>{i === 0 ? "then" : "and"}</span>
          <ActionFields action={a} onChange={(next) => setAction(i, next)} />
        </div>
      ))}
      <div className="across">
        <button type="submit" className="button main">
          Keep this rule
        </button>
        <Button onPress={() => setRule({ ...rule, actions: [...rule.actions, newAction("add_label")] })}>Do one more thing</Button>
        <Button kind="bare" onPress={onClose}>
          Close
        </Button>
      </div>
    </Form>
  );
}
