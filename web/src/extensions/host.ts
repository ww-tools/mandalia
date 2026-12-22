// Builds the host context of one module (spec 05 section 2). The page's own session carries every call; the kernel
// scopes what the module may do by the permissions it declared (`ModuleInfo.permissions`).
import { API_PREFIX } from '../api/client.ts';
import type { StreamMessage } from '../api/types.ts';
import type { HostContext, MandaliaEvent } from './host-context.ts';

export interface HostDeps {
  moduleId: string;
  navigate: (path: string) => void;
  /** Calls `listener` for every stream message; returns a function that stops it. */
  subscribe: (listener: (m: StreamMessage) => void) => () => void;
  /** The pack the page wears now, and a way to hear it change. */
  theme: { id: () => string; onChange: (handler: () => void) => () => void };
  /** For tests: replaces `fetch`. */
  fetch?: typeof fetch;
}

function cleanPath(path: string): string {
  if (!path.startsWith('/') || path.startsWith('//') || path.includes('..')) throw new TypeError(`An extension path starts with one "/" and has no "..": ${path}`);
  return path;
}

function withWindow(init: RequestInit | undefined): RequestInit {
  const headers = new Headers(init?.headers);
  headers.set('X-Window', '1');
  const method = (init?.method ?? 'GET').toUpperCase();
  if (method !== 'GET' && method !== 'HEAD' && !headers.has('Idempotency-Key')) headers.set('Idempotency-Key', crypto.randomUUID());
  return { ...init, headers, credentials: 'same-origin' };
}

export function createHostContext(deps: HostDeps): HostContext {
  const doFetch = deps.fetch ?? ((input: string, init?: RequestInit) => window.fetch(input, init));
  const base = `${API_PREFIX}/modules/${encodeURIComponent(deps.moduleId)}/routes`;
  return {
    apiVersion: '1',
    api: { fetch: (path, init) => doFetch(`${API_PREFIX}${cleanPath(path)}`, withWindow(init)) },
    module: { fetch: (path, init) => doFetch(`${base}${cleanPath(path)}`, withWindow(init)) },
    events: {
      subscribe: (kinds, handler) =>
        deps.subscribe((m) => {
          if (m.type !== 'audit') return;
          if (!kinds.some((k) => m.kind.startsWith(k))) return;
          const event: MandaliaEvent = { seq: m.seq, kind: m.kind, stream: m.stream, at: m.at, summary: m.summary };
          try {
            handler(event);
          } catch (e) {
            // A handler that throws is the module's problem, and must not stop the stream for the rest.
            window.reportError(e);
          }
        }),
    },
    navigate: (path) => {
      deps.navigate(cleanPath(path));
    },
    theme: {
      get id(): string {
        return deps.theme.id();
      },
      onChange: (handler) => {
        let last = deps.theme.id();
        return deps.theme.onChange(() => {
          const now = deps.theme.id();
          if (now === last) return;
          last = now;
          handler(now);
        });
      },
    },
  };
}
