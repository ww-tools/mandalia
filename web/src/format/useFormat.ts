import { useMemo } from 'react';
import { usePreferences } from '../theme/preferences.tsx';
import { formatDate, formatMoney, formatSince, formatTime } from './index.ts';
import type { Money } from '../api/types.ts';

/** Format helpers bound to the person's choices. They re-run when the words or the choices change. */
export function useFormat(): {
  time: (iso: string) => string;
  date: (iso: string) => string;
  since: (iso: string, now?: Date) => string;
  money: (m: Money) => string;
} {
  const { personal } = usePreferences();
  const f = personal.formats;
  return useMemo(
    () => ({
      time: (iso: string) => formatTime(iso, f),
      date: (iso: string) => formatDate(iso),
      since: (iso: string, now: Date = new Date()) => formatSince(iso, now),
      money: (m: Money) => formatMoney(m, f),
    }),
    [f],
  );
}
