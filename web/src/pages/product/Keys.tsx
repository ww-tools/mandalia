import { useState } from "react";
import { Button, Confirm } from "../../../../vendor/petal/ui";
import type { KeyState } from "../../api/types/KeyState.ts";
import { send, sends } from "../../data/cache.ts";

/** One key: whether it is there, where to get it, and a box for it. What is saved is never shown. */
function KeyRow({ path, keyState: k }: { path: string; keyState: KeyState }) {
  const [value, setValue] = useState("");
  const at = `${path}/keys/${k.name}`;
  const save = async (): Promise<void> => {
    await send("POST", at, { value }, ["state"]);
    setValue("");
  };
  return (
    <li className="key-row">
      <p>
        <strong className="key-name">{k.name}</strong> <span className={k.saved ? "soft" : "stuck"}>{k.saved ? "Saved" : "Missing"}</span>
      </p>
      <p>{k.from}</p>
      <form className="across add-named" onSubmit={sends(save)}>
        <input /* petal: Field cannot keep a browser from filling in a password of its own */
          className="field"
          type="password"
          autoComplete="new-password"
          spellCheck={false}
          aria-label={`Key for ${k.name}`}
          value={value}
          onChange={(event) => setValue(event.target.value)}
        />
        <Button submit label={`${k.saved ? "Replace" : "Save"} ${k.name}`}>
          {k.saved ? "Replace key" : "Save key"}
        </Button>
      </form>
      {k.saved && (
        <div>
          <Confirm name={`Remove ${k.name}`} onYes={() => send("DELETE", at, undefined, ["state"])} />
        </div>
      )}
    </li>
  );
}

/** The keys of the services a product uses. */
export function Keys({ product, keys }: { product: { id: number; key: string }; keys: readonly KeyState[] }) {
  return (
    <>
      <p>Some services ask for a key, a kind of password. mandalia gives it to the product while it runs and never shows it again.</p>
      <ul className="ruled">
        {keys.map((k) => (
          // By product too, or one shows what was typed for another.
          <KeyRow key={`${product.id}:${k.name}`} path={`/products/${product.key}`} keyState={k} />
        ))}
      </ul>
    </>
  );
}
