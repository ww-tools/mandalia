import { useState } from "react";
import { Button, EditableText, Field } from "../../../../vendor/petal/ui";
import type { MilestoneRow } from "../../api/types/MilestoneRow.ts";
import type { Named } from "../../api/types/Named.ts";
import { attempt, send, sends } from "../../data/cache.ts";
import { listed } from "../../words/words.ts";

function AddNamed({ path, what }: { path: string; what: string }) {
  const [name, setName] = useState("");
  const add = async (): Promise<void> => {
    if (name.trim() === "") return;
    await send("POST", path, { name: name.trim() }, ["state"]);
    setName("");
  };
  return (
    <form className="across add-named" onSubmit={sends(add)}>
      <input /* petal: Field has no placeholder */
        className="field"
        aria-label={`Name of a new ${what}`}
        placeholder={`Name of a new ${what}`}
        value={name}
        onChange={(event) => setName(event.target.value)}
      />
      <Button submit>Add {what}</Button>
    </form>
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
      <EditableText label={`Name of milestone ${m.name}`} value={m.name} version={0} onSave={(name) => save({ name })} />
      <div className="when">
        <Field type="date" label="From" value={m.starts_on ?? ""} onChange={(value) => void save({ starts_on: date(value) })} />
      </div>
      <div className="when">
        <Field type="date" label="to" value={m.due_on ?? ""} onChange={(value) => void save({ due_on: date(value) })} />
      </div>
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
