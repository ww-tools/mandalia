// Home: the board's request list, Needs you and Activity. Owned by the home view; the foundation wrote the first version.
import type { ActivityLine, NeedsYouItem, TicketSummary } from '../../types.ts';
import type { MockKernel } from '../kernel.ts';
import { role } from '../seed.ts';
import { iso } from '../state.ts';
import { fail, paginate, route } from './types.ts';
import type { HandlerGroup } from './types.ts';

export function summaryOf(t: TicketSummary): TicketSummary {
  return {
    id: t.id,
    project: t.project,
    project_name: t.project_name,
    kind: t.kind,
    title: t.title,
    stage: t.stage,
    column: t.column,
    effort: t.effort,
    who: t.who,
    since: t.since,
    note: t.note,
    waiting_on_you: t.waiting_on_you,
    published_at: t.published_at,
  };
}

/** Adds an Activity line and the audit event for it. */
export function record(k: MockKernel, kind: string, line: Omit<ActivityLine, 'seq' | 'at' | 'project_name'> & { project_name?: string }): void {
  const s = k.state;
  const name = line.project_name ?? s.projects.find((p) => p.id === line.project)?.name ?? line.project;
  s.activity.unshift({ ...line, seq: s.seq + 1, at: iso(s, 0), project_name: name });
  k.audit(kind, line.ticket ?? line.project ?? 'mandalia', line.sentence);
}

export function dropNeeds(k: MockKernel, id: string): NeedsYouItem | undefined {
  const i = k.state.needsYou.findIndex((n) => n.id === id);
  if (i < 0) return undefined;
  return k.state.needsYou.splice(i, 1)[0];
}

export function refreshProjectCounts(k: MockKernel): void {
  const s = k.state;
  for (const p of s.projects) {
    p.counts = { requests_open: s.tickets.filter((t) => t.project === p.id && t.stage !== 'published' && t.stage !== 'cancelled').length, needs_you: s.needsYou.filter((n) => n.project === p.id).length };
  }
}

export const home: HandlerGroup = [
  route('GET /tickets', (r, k) => {
    const project = r.query.get('project');
    const state = r.query.get('state');
    const human = r.query.get('needs_human');
    let list = k.state.tickets.filter((t) => (project === null || t.project === project) && (state === null || t.stage === state) && (human === null || (human === 'true') === (t.waiting_on_you !== null)));
    list = [...list].sort((a, b) => b.since.localeCompare(a.since));
    return paginate(list.map(summaryOf), r.query);
  }),
  route('GET /needs-you', (r, k) => {
    const project = r.query.get('project');
    const list = k.state.needsYou.filter((n) => project === null || n.project === project);
    return paginate([...list].sort((a, b) => a.asked_at.localeCompare(b.asked_at)), r.query);
  }),
  route('POST /questions/{id}/answer', (r, k) => {
    const item = k.state.needsYou.find((n) => n.id === r.params['id']);
    if (item === undefined) return fail(404, 'not_found', 'That question is not waiting any more.');
    if (item.kind !== 'question' && item.kind !== 'todo') return fail(400, 'bad_request', 'That is not a question.');
    const option = r.body.option;
    const ticket = k.state.tickets.find((t) => t.id === item.ticket);
    dropNeeds(k, item.id);
    if (ticket !== undefined) {
      ticket.stage = 'writing';
      ticket.column = 'building';
      ticket.waiting_on_you = null;
      ticket.note = null;
      ticket.who = role('implement');
      ticket.since = iso(k.state, 0);
    }
    record(k, 'question.answered', { actor: { kind: 'you' }, sentence: item.kind === 'todo' ? (option === 'skip' ? 'You skipped a step that only you can do.' : 'You did a step that only you can do.') : `You answered a question about ${item.ticket_title ?? 'a request'}.`, project: item.project, ticket: item.ticket, detail: null });
    refreshProjectCounts(k);
    return { answered: item.id };
  }),
  route('POST /approvals/{step}/decide', (r, k) => {
    const item = k.state.needsYou.find((n) => n.kind === 'approval' && n.step === r.params['step']);
    if (item === undefined) return fail(404, 'not_found', 'That approval is not waiting any more.');
    const ticket = k.state.tickets.find((t) => t.id === item.ticket);
    dropNeeds(k, item.id);
    if (ticket !== undefined) {
      ticket.waiting_on_you = null;
      ticket.note = null;
      ticket.since = iso(k.state, 0);
      if (r.body.approved) {
        ticket.stage = 'published';
        ticket.column = 'done_today';
        ticket.published_at = iso(k.state, 0);
        ticket.merged_commit = 'f00dfee';
        ticket.undo = { available: true };
        ticket.plain_summary = `${ticket.title} is done and published.`;
      } else {
        ticket.stage = 'writing';
        ticket.column = 'building';
        ticket.who = role('implement');
      }
    }
    record(k, r.body.approved ? 'ticket.published' : 'ticket.changes_asked', { actor: null, sentence: r.body.approved ? `${item.ticket_title ?? 'The change'} on ${item.project_name} was published. You approved it.` : `You asked for changes to ${item.ticket_title ?? 'a request'}.`, project: item.project, ticket: item.ticket, detail: null });
    refreshProjectCounts(k);
    return { decided: item.id };
  }),
  route('GET /activity', (r, k) => {
    const project = r.query.get('project');
    const ticket = r.query.get('ticket');
    const list = k.state.activity.filter((a) => (project === null || a.project === project) && (ticket === null || a.ticket === ticket));
    return paginate([...list].sort((a, b) => b.seq - a.seq), r.query);
  }),
];
