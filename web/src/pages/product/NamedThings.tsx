import { useState } from "react";
import { Button } from "../../../../vendor/petal/ui";
import type { Named } from "../../api/types/Named.ts";
import { send, sends } from "../../data/cache.ts";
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
