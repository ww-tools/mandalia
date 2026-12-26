import { useState } from "react";
import type { MilestoneRow } from "../../api/types/MilestoneRow.ts";
import type { Named } from "../../api/types/Named.ts";
import { attempt, send } from "../../data/cache.ts";
import { EditableText } from "../../ui/EditableText.tsx";
import { Form } from "../../ui/Form.tsx";
import { listed } from "../../words/words.ts";

function AddNamed({ path, what }: { path: string; what: string }) {
  const [name, setName] = useState("");
  const add = async (): Promise<void> => {
    if (name.trim() === "") return;
    const made = await attempt(send("POST", path, { name: name.trim() }, ["state"]));
    if (made !== null) setName("");
  };
  return (
    <Form className="across add-named" onSend={add}>
      <input
        className="field"
        aria-label={`Name of a new ${what}`}
        placeholder={`Name of a new ${what}`}
        value={name}
        onChange={(event) => setName(event.target.value)}
      />
      <button type="submit" className="button">
        Add {what}
      </button>
    </Form>
  );
}

export function NamedThings({ path, things, what }: { path: string; things: readonly Named[]; what: string }) {
  return (
    <>
      {things.length > 0 && <p>{listed(things.map((t) => t.name))}.</p>}
      <AddNamed path={path} what={what} />
    </>
  );
}

function MilestoneLine({ milestone: m }: { milestone: MilestoneRow }) {
  const save = async (change: Partial<Pick<MilestoneRow, "name" | "starts_on" | "due_on">>): Promise<boolean> => {
    const body = { name: m.name, starts_on: m.starts_on, due_on: m.due_on, ...change };
    return (await attempt(send("PATCH", `/milestones/${m.id}`, body, ["state"]))) !== null;
  };
  const date = (value: string): string | null => (value === "" ? null : value);
  return (
    <li className="milestone-line">
      <EditableText single label={`Name of milestone ${m.name}`} value={m.name} version={0} onSave={(name) => save({ name })} />
      <label>
        <span className="soft">From</span>
        <input type="date" className="field" value={m.starts_on ?? ""} onChange={(event) => void save({ starts_on: date(event.target.value) })} />
      </label>
      <label>
        <span className="soft">to</span>
        <input type="date" className="field" value={m.due_on ?? ""} onChange={(event) => void save({ due_on: date(event.target.value) })} />
      </label>
    </li>
  );
}

export function Milestones({ productPath, milestones }: { productPath: string; milestones: readonly MilestoneRow[] }) {
  return (
    <>
      {milestones.length > 0 && (
        <ul className="ruled">
          {milestones.map((m) => (
            <MilestoneLine key={m.id} milestone={m} />
          ))}
        </ul>
      )}
      <AddNamed path={`${productPath}/milestones`} what="milestone" />
    </>
  );
}
