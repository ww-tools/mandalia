import { describe, expect, it } from 'vitest';
import { formatMoney, formatSince, greetingPeriod } from './index.ts';

describe('formats', () => {
  it('says how long ago, in short words', () => {
    const now = new Date('2026-12-21T15:04:00Z');
    expect(formatSince('2026-12-21T14:52:00Z', now)).toMatch(/12 min/);
    expect(formatSince('2026-12-21T12:04:00Z', now)).toMatch(/3 h/);
    expect(formatSince('2026-12-19T15:04:00Z', now)).toMatch(/2 d/);
  });
  it('chooses a greeting for the time of day', () => {
    expect(greetingPeriod(new Date('2026-12-21T08:00:00'))).toBe('morning');
    expect(greetingPeriod(new Date('2026-12-21T14:00:00'))).toBe('afternoon');
    expect(greetingPeriod(new Date('2026-12-21T20:00:00'))).toBe('evening');
  });
  it('writes money with the sign the person chose, or the currency', () => {
    const base = { clock: 'system', week_starts: 'system', date: 'system', currency_sign: 'system' } as const;
    expect(formatMoney({ amount: 3.1, currency: 'USD' }, base)).toContain('3.10');
    expect(formatMoney({ amount: 3.1, currency: 'USD' }, { ...base, currency_sign: 'kr' })).toContain('kr');
  });
  it('writes "at least" before a figure with a part that is not known', () => {
    const base = { clock: 'system', week_starts: 'system', date: 'system', currency_sign: '$' } as const;
    expect(formatMoney({ amount: 3.1, currency: 'USD', at_least: true }, base)).toBe('at least $3.10');
  });
});
