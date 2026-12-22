// Handlers every view shares: the status and the global pause. Owned by the foundation; views leave it alone.
import type { Counts, Status } from '../../types.ts';
import type { MockKernel } from '../kernel.ts';
import { route } from './types.ts';
import type { HandlerGroup } from './types.ts';

export function countsOf(k: MockKernel): Counts {
  const t = k.state.tickets;
  const total = Number(k.state.config.values['limits.max_parallel'] ?? 4);
  const building = t.filter((x) => x.column === 'building').length;
  return {
    building,
    checking: t.filter((x) => x.column === 'checking').length,
    waiting: t.filter((x) => x.column === 'asked').length,
    ready_for_you: t.filter((x) => x.column === 'ready_for_you').length,
    done_today: t.filter((x) => x.column === 'done_today').length,
    needs_you: k.state.needsYou.length,
    workers_busy: Math.min(building, total),
    workers_total: total,
  };
}

export function statusOf(k: MockKernel): Status {
  const s = k.state;
  return {
    instance: s.instance,
    paused: s.paused,
    publishing: s.config.values['policy.merge'] === 'auto' ? 'auto' : 'ask',
    counts: countsOf(k),
    usage: s.usage,
    spending_today: { spent: { amount: s.spending.spent, currency: s.spending.currency }, limit: s.spending.limit === null ? null : { amount: s.spending.limit, currency: s.spending.currency } },
    banners: s.banners,
    now: s.now.toISOString(),
  };
}

export const core: HandlerGroup = [
  route('GET /status', (_r, k) => statusOf(k)),
  route('POST /pause', (_r, k) => {
    k.state.paused = true;
    k.audit('control.paused', 'control', 'All work was paused.');
    return statusOf(k);
  }),
  route('POST /resume', (_r, k) => {
    k.state.paused = false;
    k.audit('control.resumed', 'control', 'Work was resumed.');
    return statusOf(k);
  }),
];
