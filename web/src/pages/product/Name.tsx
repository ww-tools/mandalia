import { Button, Dialog, Field } from "petal";
import { useState } from "react";
import { call } from "../../api/client.ts";
import type { ProductDetail, Renaming } from "../../api/shapes.ts";
import type { Product } from "../../api/types/Product.ts";
import { attempt, dataOf, send, sends, useQuery } from "../../data/cache.ts";
import { focusFirst } from "../../parts/focusFirst.ts";
import { listed } from "../../words/words.ts";

// The short name is the address on the computer. At the phone a product keeps its port, whatever its name.
const phone = (): boolean => location.protocol === "https:";
const shown = (slug: string): string => (phone() ? `${slug}.localhost` : `${slug}.localhost:${location.port}`);
const where = (): string => (phone() ? " on your computer" : "");
const previewOf = (p: Product, name: string): string => `/products/${p.key}/rename?name=${encodeURIComponent(name)}`;

/** What a new name changes and what stays, read before the yes. */
function Consequences({ detail, name, will }: { detail: ProductDetail; name: string; will: Renaming }) {
  const p = detail.product;
  const moves = will.address !== p.slug;
  const [folder, free] = will.folder ?? [null, false];
  const copy = p.github_url?.replace(/^https:\/\//, "");
  const follows = `Its copy on GitHub, at ${copy}, is renamed to ${will.repository}, unless that name is taken there or you renamed it there yourself. The old address goes on leading to it.`;
  return (
    <>
      <h3>What changes</h3>
      <ul>
        {name !== p.name && <li>mandalia calls it {name}.</li>}
        {moves && (
          <li>
            Its address{where()} becomes <b>{shown(will.address)}</b>. The old one, {shown(p.slug)}, goes on leading to it.
            {phone() && " On your phone it stays the same."}
          </li>
        )}
        {moves && folder !== null && folder !== will.address && free && <li>Its folder on this computer is renamed to {will.address}.</li>}
        {will.repository !== null && <li>{follows}</li>}
      </ul>
      <h3>What stays</h3>
      <ul>
        {!moves && (
          <li>
            Its address{where()} stays {shown(p.slug)}
            {will.taken === null ? "." : `, because ${will.taken} is or was another product’s.`}
          </li>
        )}
        {moves && folder !== null && folder !== will.address && !free && (
          <li>Its folder keeps the name {folder}, because something in it is open or changed, or the new name is in use there.</li>
        )}
        <li>Its tickets, saved data and pictures.</li>
        {copy !== undefined && will.repository === null && <li>Its copy on GitHub, at {copy}.</li>}
        {p.public_url !== null && <li>Its published address, {p.public_url}. Nothing is published anew.</li>}
        {detail.used_by.length > 0 && <li>{listed(detail.used_by)} can go on using it.</li>}
      </ul>
      {moves && will.browser && (
        <p className="stuck">
          It saves things in your browser, such as choices or entries. They stay with the old address, so at the new one it starts without them.
        </p>
      )}
    </>
  );
}

/** Its name and address. Renaming puts a field in its place and asks before it does it. */
export function Name({ detail }: { detail: ProductDetail }) {
  const p = detail.product;
  const [name, setName] = useState<string | null>(null);
  const [asked, setAsked] = useState<{ name: string; will: Renaming } | null>(null);
  // One renamed before addresses followed names still has the old one.
  const fitting = dataOf(useQuery<Renaming>(`${previewOf(p, p.name)}&at=${p.slug}`));
  const misfit = fitting !== null && fitting.address !== p.slug;

  const ask = async (to: string): Promise<void> => {
    setAsked({ name: to, will: await call<Renaming>("GET", previewOf(p, to)) });
  };
  const rename = async (to: string, address: string): Promise<void> => {
    await send("PATCH", `/products/${p.key}`, { name: to, address }, ["state"]);
    setName(null);
  };
  const next = async (): Promise<void> => {
    const to = name?.trim() ?? "";
    if (to === "" || to === p.name) return setName(null);
    // An idea that is still being planned has no address to tell of.
    if (p.slug === `new-${p.id}`) return rename(to, p.slug);
    await ask(to);
  };
  return (
    <>
      {name !== null ? (
        <form className="across add-named unnamed" ref={focusFirst} onSubmit={sends(next)}>
          <Field label="Name of the product" value={name} onChange={setName} />
          <Button submit>Continue</Button>
          <Button kind="bare" onPress={() => setName(null)}>
            Cancel
          </Button>
        </form>
      ) : (
        <div className="across">
          <p>{p.name}</p>
          <Button onPress={() => setName(p.name)}>Rename</Button>
        </div>
      )}
      {misfit && name === null && (
        <div className="across">
          <p>
            Its address{where()} is still {shown(p.slug)}.
          </p>
          <Button onPress={() => attempt(ask(p.name))}>Change its address</Button>
        </div>
      )}
      {p.folder !== null && !p.folder_due && p.folder !== p.slug && (
        <p className="soft">
          Its folder on this computer is still called {p.folder}. It was not renamed, because something in it was open or changed, or the new name was in use
          there.
        </p>
      )}
      <Dialog
        title={asked === null || asked.name === p.name ? "Change its address?" : `Rename it to ${asked.name}?`}
        open={asked !== null}
        onClose={() => setAsked(null)}>
        {asked !== null && <Consequences detail={detail} name={asked.name} will={asked.will} />}
        <div className="across">
          <Button
            kind="main"
            onPress={() => {
              if (asked === null) return;
              setAsked(null);
              return attempt(rename(asked.name, asked.will.address));
            }}>
            {asked !== null && asked.name === p.name ? "Change address" : "Rename"}
          </Button>
          <Button kind="bare" onPress={() => setAsked(null)}>
            Cancel
          </Button>
        </div>
      </Dialog>
    </>
  );
}
