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

/** Another page that keeps the chosen product. */
export function pageFor(address: Address, path: string): string {
  const product = address.query.get("product");
  return product === null ? path : `${path}?product=${encodeURIComponent(product)}`;
}
