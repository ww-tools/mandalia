// The event stream, opened once for the whole window. Views read it through `useStreamEvents` and
// `useConnection`; none opens its own.
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { useApi } from './context.tsx';
import type { StreamState } from './client.ts';
import type { StreamMessage } from './types.ts';

export type Connection = { state: 'connecting' } | { state: 'open' } | { state: 'dropped'; since: string };

interface StreamValue {
  connection: Connection;
  subscribe: (listener: (m: StreamMessage) => void) => () => void;
}

const StreamContext = createContext<StreamValue | null>(null);

export interface StreamProviderProps {
  children: ReactNode;
  /** Turn the stream off (a page that is only drawn once, such as a test of one view). */
  enabled?: boolean;
  /** For tests: wait this long before reconnecting. */
  backoff?: (attempt: number) => number;
}

export function StreamProvider({ children, enabled = true, backoff }: StreamProviderProps): React.JSX.Element {
  const client = useApi();
  const [connection, setConnection] = useState<Connection>({ state: 'connecting' });
  const listeners = useRef(new Set<(m: StreamMessage) => void>());

  useEffect(() => {
    if (!enabled) return;
    const handle = client.stream({
      onMessage: (m) => {
        listeners.current.forEach((l) => {
          l(m);
        });
      },
      onState: (s: StreamState) => {
        if (s.state === 'dropped') setConnection({ state: 'dropped', since: s.since });
        else setConnection(s);
      },
      ...(backoff === undefined ? {} : { backoff }),
    });
    return () => {
      handle.close();
    };
  }, [client, enabled, backoff]);

  const subscribe = useCallback((l: (m: StreamMessage) => void) => {
    listeners.current.add(l);
    return () => {
      listeners.current.delete(l);
    };
  }, []);
  const value = useMemo(() => ({ connection, subscribe }), [connection, subscribe]);
  return <StreamContext.Provider value={value}>{children}</StreamContext.Provider>;
}

/** The state of the stream: connecting, open, or dropped since a time (spec 03 section 10). */
export function useConnection(): Connection {
  return useContext(StreamContext)?.connection ?? { state: 'open' };
}

/** Calls `handler` for every message. The latest handler is always used; no need to memoise it. */
export function useStreamEvents(handler: (m: StreamMessage) => void): void {
  const ctx = useContext(StreamContext);
  const ref = useRef(handler);
  ref.current = handler;
  const subscribe = ctx?.subscribe;
  useEffect(() => {
    if (subscribe === undefined) return;
    return subscribe((m) => {
      ref.current(m);
    });
  }, [subscribe]);
}
