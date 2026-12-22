// Times, dates and money as the person chose to see them (personal.toml [formats]). Words come from the table.
import type { Money, Personal } from '../api/types.ts';
import { t } from '../words/index.ts';

type Formats = Personal['formats'];

export function formatTime(iso: string, formats: Formats): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return t('fmt.unknown');
  const hour12 = formats.clock === '12' ? true : formats.clock === '24' ? false : undefined;
  return new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit', ...(hour12 === undefined ? {} : { hour12 }) }).format(d);
}

export function formatDate(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return t('fmt.unknown');
  return new Intl.DateTimeFormat(undefined, { weekday: 'long', day: 'numeric', month: 'long' }).format(d);
}

/** "12 min", "3 h", "2 d": how long ago. */
export function formatSince(iso: string, now: Date): string {
  const then = new Date(iso).getTime();
  if (Number.isNaN(then)) return t('fmt.unknown');
  const minutes = Math.floor((now.getTime() - then) / 60000);
  if (minutes < 1) return t('fmt.just_now');
  if (minutes < 60) return t('fmt.minutes', { n: minutes });
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return t('fmt.hours', { n: hours });
  return t('fmt.days', { n: Math.floor(hours / 24) });
}

export function formatMoney(m: Money, formats: Formats): string {
  const amount = plainMoney(m, formats);
  return m.at_least === true ? t('fmt.at_least', { amount }) : amount;
}

function plainMoney(m: Money, formats: Formats): string {
  const sign = formats.currency_sign;
  if (sign === 'system') return new Intl.NumberFormat(undefined, { style: 'currency', currency: m.currency }).format(m.amount);
  return `${sign}${new Intl.NumberFormat(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 }).format(m.amount)}`;
}

export function greetingPeriod(date: Date): 'morning' | 'afternoon' | 'evening' {
  const h = date.getHours();
  if (h < 12) return 'morning';
  if (h < 18) return 'afternoon';
  return 'evening';
}
