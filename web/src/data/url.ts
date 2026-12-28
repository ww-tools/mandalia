import { useSyncExternalStore } from "react";

export interface Address {
  path: string;
  query: URLSearchParams;
}

let current = "";
let parsed: Address = { path: "/", query: new URLSearchParams() };

function read(): Address {
  const href = location.pathname + location.search;
  if (href !== current) {
    current = href;
    parsed = { path: location.pathname, query: new URLSearchParams(location.search) };
  }
  return parsed;
}

const listeners = new Set<() => void>();

function announce(): void {
  for (const listener of [...listeners]) listener();
}

function subscribe(listener: () => void): () => void {
  if (listeners.size === 0) addEventListener("popstate", announce);
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) removeEventListener("popstate", announce);
  };
}

export function useAddress(): Address {
  return useSyncExternalStore(subscribe, read);
}

export function go(href: string, how: "push" | "replace" = "push"): void {
  if (href === location.pathname + location.search) return;
  if (how === "push") history.pushState(null, "", href);
  else history.replaceState(null, "", href);
  announce();
}

/** The same page with some parts of the query changed. Null or "" removes a part. */
export function withQuery(address: Address, changes: Record<string, string | null>): string {
  const query = new URLSearchParams(address.query);
  for (const [name, value] of Object.entries(changes)) {
    if (value === null || value === "") query.delete(name);
    else query.set(name, value);
  }
  const text = query.toString();
  return address.path + (text === "" ? "" : `?${text}`);
}

/** The product the address is about: the chosen one, or the one whose page it is. */
export function productOf(address: Address): string | null {
  const [, page, key] = address.path.split("/");
  return page === "products" && key !== undefined && key !== "" ? decodeURIComponent(key) : address.query.get("product");
}

/** Another page that keeps the chosen product. */
export function pageFor(address: Address, path: string): string {
  const product = productOf(address);
  if (product === null) return path;
  return path === "/products" ? `${path}/${encodeURIComponent(product)}` : `${path}?product=${encodeURIComponent(product)}`;
}

/** The address as it is written now, when it names a product by a key it had before. Else null. */
export function renamed(address: Address, products: readonly { key: string; old_keys: readonly string[] }[]): string | null {
  const now = new Map(products.flatMap((p) => p.old_keys.map((old) => [old, p.key] as const)));
  let moved = false;
  const product = (text: string): string => {
    const to = now.get(text.toUpperCase());
    moved ||= to !== undefined;
    return to ?? text;
  };
  const ticket = (text: string): string => text.replace(/^[a-z]+\d*(?=-\d+$)/i, product);
  const parts = address.path.split("/");
  const [, page, name] = parts;
  if (name !== undefined && page === "products") parts[2] = product(name);
  if (name !== undefined && page === "ticket") parts[2] = ticket(name);
  const query = new URLSearchParams(address.query);
  for (const [part, write] of [
    ["product", product],
    ["ticket", ticket],
  ] as const) {
    const value = query.get(part);
    if (value !== null) query.set(part, write(value));
  }
  const text = query.toString();
  return moved ? parts.join("/") + (text === "" ? "" : `?${text}`) : null;
}
