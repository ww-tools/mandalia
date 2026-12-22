// Data hooks every view uses: `useResource` to read, `useAction` to change.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ApiClient } from './client.ts';
import { toApiError } from './errors.ts';
import type { ApiRequestError } from './errors.ts';
import { useApi } from './context.tsx';
import { useStreamEvents } from './stream.tsx';

export type Resource<T> =
  | { state: 'loading' }
  | { state: 'ready'; data: T; reloading: boolean }
  | { state: 'error'; error: ApiRequestError };

export interface UseResourceOptions {
  /** Re-read when a stream event of one of these kinds arrives (a prefix such as `ticket.`), at most every 150 ms. */
  refreshOn?: readonly string[];
  /** Skip loading (for example until a project is chosen). */
  enabled?: boolean;
}

/**
 * Reads something and keeps it. `load` gets the client and an abort signal; give it a stable identity with
 * `deps`. Returns the resource and a `reload`. A reload keeps showing the old data while it runs.
 */
export function useResource<T>(
  load: (client: ApiClient, signal: AbortSignal) => Promise<T>,
  deps: readonly unknown[],
  options: UseResourceOptions = {},
): { resource: Resource<T>; reload: () => void } {
  const client = useApi();
  const [resource, setResource] = useState<Resource<T>>({ state: 'loading' });
  const [tick, setTick] = useState(0);
  const loadRef = useRef(load);
  loadRef.current = load;
  const enabled = options.enabled ?? true;

  useEffect(() => {
    if (!enabled) return;
    const abort = new AbortController();
    setResource((r) => (r.state === 'ready' ? { ...r, reloading: true } : { state: 'loading' }));
    loadRef
      .current(client, abort.signal)
      .then((data) => {
        if (!abort.signal.aborted) setResource({ state: 'ready', data, reloading: false });
      })
      .catch((e: unknown) => {
        if (abort.signal.aborted) return;
        setResource({ state: 'error', error: toApiError(e) });
      });
    return () => {
      abort.abort();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `deps` is the caller's list
  }, [client, tick, enabled, ...deps]);

  const reload = useCallback(() => {
    setTick((n) => n + 1);
  }, []);

  const kinds = options.refreshOn;
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useStreamEvents((m) => {
    if (kinds === undefined || m.type !== 'audit') return;
    if (!kinds.some((k) => m.kind.startsWith(k))) return;
    if (timer.current !== null) return;
    timer.current = setTimeout(() => {
      timer.current = null;
      setTick((n) => n + 1);
    }, 150);
  });
  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );

  return { resource, reload };
}

export type ActionState<R> =
  | { state: 'idle' }
  | { state: 'running' }
  | { state: 'done'; result: R }
  | { state: 'failed'; error: ApiRequestError };

/** Runs a change. `run` resolves to the result or to null when it failed (the error is in `action`). */
export function useAction<A extends unknown[], R>(
  fn: (client: ApiClient, ...args: A) => Promise<R>,
): { action: ActionState<R>; run: (...args: A) => Promise<R | null>; reset: () => void } {
  const client = useApi();
  const [action, setAction] = useState<ActionState<R>>({ state: 'idle' });
  const fnRef = useRef(fn);
  fnRef.current = fn;
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const run = useCallback(
    async (...args: A): Promise<R | null> => {
      setAction({ state: 'running' });
      try {
        const result = await fnRef.current(client, ...args);
        if (mounted.current) setAction({ state: 'done', result });
        return result;
      } catch (e) {
        if (mounted.current) setAction({ state: 'failed', error: toApiError(e) });
        return null;
      }
    },
    [client],
  );
  const reset = useCallback(() => {
    setAction({ state: 'idle' });
  }, []);
  return { action, run, reset };
}
