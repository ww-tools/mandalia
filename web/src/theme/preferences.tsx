// What the person chose for themself (personal.toml): look, name, formats. Applied to the page at once.
// Before the kernel has a data root (setup), a change stays local: `update(patch, { persist: false })`.
import { mergePersonal } from '../api/personal.ts';
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import { useApi } from '../api/context.tsx';
import { toApiError } from '../api/errors.ts';
import type { ApiRequestError } from '../api/errors.ts';
import type { Personal, PersonalPatch } from '../api/types.ts';
import { applyLook, DEFAULT_LOOK } from './apply.ts';

export const DEFAULT_PERSONAL: Personal = {
  you: { name: '', greeting: true },
  look: DEFAULT_LOOK,
  notice: { when_needed: 'notice', quiet_from: '', quiet_until: '' },
  activity: { detail: 'plain' },
  home: { landing: 'all-projects', activity_shown: true, hidden_views: [] },
  formats: { clock: 'system', week_starts: 'system', date: 'system', currency_sign: 'system' },
};

const CACHE_KEY = 'mandalia.look';

function readCache(): Personal['look'] | null {
  try {
    const raw = window.localStorage.getItem(CACHE_KEY);
    if (raw === null) return null;
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed === 'object' && parsed !== null) return { ...DEFAULT_LOOK, ...(parsed as Partial<Personal['look']>) };
  } catch {
    // no cache: the defaults are fine
  }
  return null;
}

function writeCache(look: Personal['look']): void {
  try {
    window.localStorage.setItem(CACHE_KEY, JSON.stringify(look));
  } catch {
    // private mode: nothing to keep
  }
}

interface PreferencesValue {
  personal: Personal;
  /** True once the kernel's copy has been read (or failed to be). */
  loaded: boolean;
  /** Apply a change now. Saved to the kernel unless `persist` is false. */
  update: (patch: PersonalPatch, options?: { persist?: boolean }) => Promise<ApiRequestError | null>;
}

const PreferencesContext = createContext<PreferencesValue | null>(null);

export function PreferencesProvider({ children, initial }: { children: ReactNode; initial?: Personal }): React.JSX.Element {
  const api = useApi();
  const [personal, setPersonal] = useState<Personal>(() => {
    const cached = readCache();
    const base = initial ?? DEFAULT_PERSONAL;
    return cached === null ? base : { ...base, look: cached };
  });
  const [loaded, setLoaded] = useState(false);
  const [systemDark, setSystemDark] = useState(() => (typeof window.matchMedia === 'function' ? window.matchMedia('(prefers-color-scheme: dark)').matches : false));
  const latest = useRef(personal);
  latest.current = personal;
  // What this page changed, in order. An answer from the kernel was true when it was asked for: what the person has
  // changed since is put over it, so that a late answer never takes back what was typed or chosen in the meantime.
  const changes = useRef<PersonalPatch[]>([]);
  // One save at a time, in the order made, so that the kernel too ends on the newest value.
  const saving = useRef<Promise<unknown>>(Promise.resolve());
  const adopt = useCallback((answer: Personal, asked: number): Personal => {
    const now = changes.current.slice(asked).reduce(mergePersonal, answer);
    setPersonal(now);
    return now;
  }, []);

  useEffect(() => {
    if (typeof window.matchMedia !== 'function') return;
    const q = window.matchMedia('(prefers-color-scheme: dark)');
    const on = (): void => {
      setSystemDark(q.matches);
    };
    q.addEventListener('change', on);
    return () => {
      q.removeEventListener('change', on);
    };
  }, []);

  useEffect(() => {
    let live = true;
    const asked = changes.current.length;
    api
      .call('GET /personal')
      .then((p) => {
        if (!live) return;
        writeCache(adopt(p, asked).look);
      })
      .catch(() => {
        // the kernel may not have a data root yet (setup): keep the local copy
      })
      .finally(() => {
        if (live) setLoaded(true);
      });
    return () => {
      live = false;
    };
  }, [api, adopt]);

  useEffect(() => {
    applyLook(document, personal.look, systemDark);
  }, [personal.look, systemDark]);

  const update = useCallback(
    async (patch: PersonalPatch, options?: { persist?: boolean }): Promise<ApiRequestError | null> => {
      const next = mergePersonal(latest.current, patch);
      latest.current = next;
      setPersonal(next);
      const asked = changes.current.push(patch);
      if (patch.look !== undefined) writeCache(next.look);
      if (options?.persist === false) return null;
      const save = saving.current.then(() => api.call('PATCH /personal', { body: patch }));
      saving.current = save.catch(() => undefined);
      try {
        adopt(await save, asked);
        return null;
      } catch (e) {
        // The change stays on this page; the caller decides how to say it was not kept.
        return toApiError(e);
      }
    },
    [api, adopt],
  );

  const value = useMemo(() => ({ personal, loaded, update }), [personal, loaded, update]);
  return <PreferencesContext.Provider value={value}>{children}</PreferencesContext.Provider>;
}

export function usePreferences(): PreferencesValue {
  const v = useContext(PreferencesContext);
  if (v === null) throw new Error('usePreferences needs a PreferencesProvider above it');
  return v;
}
