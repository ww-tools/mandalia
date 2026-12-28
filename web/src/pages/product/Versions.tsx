import { useState } from "react";
import { Button, EditableText } from "../../../../vendor/petal/ui";
import type { Release } from "../../api/types/Release.ts";
import { attempt, send, sends } from "../../data/cache.ts";
import { day } from "../../words/time.ts";
import { count } from "../../words/words.ts";

function Version({ version: v }: { version: Release }) {
  const path = `/releases/${v.id}`;
  const save = async (change: Partial<Pick<Release, "name" | "description">>): Promise<boolean> =>
    (await attempt(send("PATCH", path, change, ["state"]))) !== null;
  const finished = v.released_at !== null;
  return (
    <li className="version">
      <div className="version-head">
        {/* A finished number is in the product itself, so it stays. */}
        {finished ? (
          <strong className="figures">{v.name}</strong>
        ) : (
          <span className="version-number figures">
            <EditableText label={`Number of version ${v.name}`} value={v.name} version={0} onSave={(name) => save({ name })} />
          </span>
        )}
        <span className="soft small figures">{v.released_at === null ? `Planned, ${count(v.tickets, "ticket")}` : `Finished ${day(v.released_at)}`}</span>
        <Button kind="bare" label={`Remove version ${v.name}`} onPress={() => send("DELETE", path, undefined, ["state"])}>
          Remove
        </Button>
      </div>
      <div className="version-brings">
        <EditableText label={`What version ${v.name} brings`} value={v.description} version={0} onSave={(description) => save({ description })} />
      </div>
      {v.notes !== "" && (
        <ul className="version-notes small" aria-label={`New in ${v.name}`}>
          {[...new Set(v.notes.split("\n"))].map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}
    </li>
  );
}

/** A product's versions, the highest first, with what is new in each. */
export function Versions({ path, versions }: { path: string; versions: readonly Release[] }) {
  const [name, setName] = useState("");
  const add = async (): Promise<void> => {
    if (name.trim() === "") return;
    await send("POST", path, { name: name.trim() }, ["state"]);
    setName("");
  };
  return (
    <>
      {versions.length === 0 ? (
        <p className="soft">None yet. The first is 0.1.0.</p>
      ) : (
        <ul className="ruled" aria-label="Versions">
          {versions.map((v) => (
            <Version key={v.id} version={v} />
          ))}
        </ul>
      )}
      <form className="across add-named" onSubmit={sends(add)}>
        <input /* petal: Field has no placeholder */
          className="field"
          aria-label="Number of a new version"
          placeholder="New version, like 1.0.0"
          value={name}
          onChange={(event) => setName(event.target.value)}
        />
        <Button submit>Add version</Button>
      </form>
    </>
  );
}
