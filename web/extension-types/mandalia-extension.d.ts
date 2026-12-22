// Generated from src/extensions/host-context.ts by `npm run gen`. Do not edit.
// Types for mandalia UI extensions: a custom element in an ES module, placed by the dashboard in a slot.
// Usage in a module:
//   import type { HostContext } from './mandalia-extension';
//   class MyPanel extends HTMLElement { host?: HostContext; connectedCallback() { ... } }
//   customElements.define('my-panel', MyPanel);

// The host context every extension element receives as its `host` property (spec 05 section 2). This file has no
// imports on purpose: `npm run gen` copies it, word for word, into the published types file for module authors
// (`web/extension-types/mandalia-extension.d.ts`).

export interface MandaliaEvent {
  seq: number;
  /** Dotted kind such as `ticket.created` or `config.changed`. */
  kind: string;
  stream: string;
  /** ISO 8601 time. */
  at: string;
  summary: string;
}

export interface HostContext {
  apiVersion: '1';
  /** The kernel's API. The path starts with `/`, for example `/tickets`. Answers with the module's own token. */
  api: { fetch(path: string, init?: RequestInit): Promise<Response> };
  /** This module's own routes, served by the module. The path starts with `/`. */
  module: { fetch(path: string, init?: RequestInit): Promise<Response> };
  /** Calls `handler` for each event whose kind starts with one of `kinds`. Returns a function that stops it. */
  events: { subscribe(kinds: string[], handler: (e: MandaliaEvent) => void): () => void };
  /** Opens a page of the application, for example `/projects` or `/requests/SITE-26`. */
  navigate(path: string): void;
  /** The colour pack the page wears now. Style with its custom properties (`--ui-...`), never literal colours. */
  theme: { id: string; onChange(handler: (id: string) => void): () => void };
}

/** What an extension element looks like to the host: any HTMLElement that accepts the context. */
export interface MandaliaExtensionElement extends HTMLElement {
  host?: HostContext;
}

/** The places an extension can be put, and the attributes the host sets on the element there. */
export interface SlotAttributes {
  nav: Record<string, never>;
  'dashboard.widget': Record<string, never>;
  'ticket.panel': { 'ticket-id': string };
  'project.panel': { 'project-id': string };
  'run.panel': { 'run-id': string };
  'settings.section': Record<string, never>;
}
