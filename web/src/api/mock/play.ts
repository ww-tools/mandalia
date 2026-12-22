// What a worker would do, played by hand for the browser tests: the mock kernel has no workers, so a test that wants
// to see a request go through to "waiting for your yes" asks for it here (serve-mock.mjs offers it as `/__play`).
// It uses the same state a real kernel's answers would show, and the same audit line, so the interface sees no
// difference.
import type { MockKernel } from './kernel.ts';
import { iso } from './state.ts';

/**
 * Builds and checks the request, then waits for the person's yes. With no id it takes the newest request that is still
 * only asked. Returns false when there is no such request.
 */
export function playToApproval(k: MockKernel, ticketId: string): boolean {
  const asked = k.state.tickets.filter((x) => x.stage === 'asked' && !x.title.startsWith('Set up'));
  const number = (id: string): number => Number(id.slice(id.lastIndexOf('-') + 1)) || 0;
  const newest = [...asked].sort((a, b) => number(b.id) - number(a.id))[0];
  const t = ticketId === '' ? newest : k.state.tickets.find((x) => x.id === ticketId);
  if (t === undefined) return false;
  t.stage = 'needs_you';
  t.column = 'ready_for_you';
  t.waiting_on_you = 'approval';
  t.note = 'Waiting for your yes';
  t.who = null;
  t.since = iso(k.state, 0);
  k.state.needsYou = k.state.needsYou.filter((n) => n.ticket !== t.id);
  k.state.needsYou.push({
    id: `NY-${t.id}`,
    project: t.project,
    project_name: t.project_name,
    ticket: t.id,
    ticket_title: t.title,
    asked_at: iso(k.state, 0),
    kind: 'approval',
    step: `${t.id}-approve`,
    summary: 'Built and checked, and nothing blocks it. It is published only when you say so.',
    files_changed: 2,
    buttons: [
      { action: 'approve', label: 'Approve', recommended: true },
      { action: 'show_change', label: 'Show the change', recommended: false },
      { action: 'ask_for_changes', label: 'Ask for changes', recommended: false },
    ],
  });
  k.audit('approval.asked', t.id, `${t.title} is built and checked. It waits for your yes.`);
  return true;
}
