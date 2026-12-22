// The status of the whole instance, kept fresh from the stream. Views read it with `useStatus()`.
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { useApi } from '../api/context.tsx';
import { toApiError } from '../api/errors.ts';
import type { ApiRequestError } from '../api/errors.ts';
import { useStreamEvents } from '../api/stream.tsx';
import type { Status } from '../api/types.ts';

interface StatusValue {
  status: Status | null;
  error: ApiRequestError | null;
  refresh: () => void;
  pause: () => Promise<void>;
  resume: () => Promise<void>;
  setPublishing: (mode: 'ask' | 'auto') => Promise<void>;
}

const StatusContext = createContext<StatusValue | null>(null);

export function StatusProvider({ children }: { children: ReactNode }): React.JSX.Element {
  const api = useApi();
  const [status, setStatus] = useState<Status | null>(null);
  const [error, setError] = useState<ApiRequestError | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const lastTick = useRef(0);

  const refresh = useCallback(() => {
    api
      .call('GET /status')
      .then((s) => {
        setStatus(s);
        setError(null);
      })
      .catch((e: unknown) => {
        setError(toApiError(e));
      });
  }, [api]);

  useEffect(() => {
    refresh();
  }, [refresh]);

  useStreamEvents((m) => {
    if (m.type === 'tick') {
      const t = Date.parse(m.at);
      if (t - lastTick.current < 15000) return;
      lastTick.current = t;
    }
    if (timer.current !== null) return;
    timer.current = setTimeout(() => {
      timer.current = null;
      refresh();
    }, 250);
  });
  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );

  const pause = useCallback(async () => {
    setStatus(await api.call('POST /pause'));
  }, [api]);
  const resume = useCallback(async () => {
    setStatus(await api.call('POST /resume'));
  }, [api]);
  const setPublishing = useCallback(
    async (mode: 'ask' | 'auto') => {
      const current = await api.call('GET /config');
      await api.call('PATCH /config', { body: { version: current.version, changes: { 'policy.merge': mode === 'ask' ? 'approval' : 'auto' } } });
      refresh();
    },
    [api, refresh],
  );

  const value = useMemo(() => ({ status, error, refresh, pause, resume, setPublishing }), [status, error, refresh, pause, resume, setPublishing]);
  return <StatusContext.Provider value={value}>{children}</StatusContext.Provider>;
}

export function useStatus(): StatusValue {
  const v = useContext(StatusContext);
  if (v === null) throw new Error('useStatus needs a StatusProvider above it');
  return v;
}
