// A request's page and the drafts that make requests. Owned by the request view.
import type { Draft, TicketDetail } from '../../types.ts';
import type { MockKernel } from '../kernel.ts';
import { plan, revise } from '../planner.ts';
import { role, ticketFromSeed } from '../seed.ts';
import { iso, nextId } from '../state.ts';
import { dropNeeds, record, refreshProjectCounts, summaryOf } from './home.ts';
import { fail, route } from './types.ts';
import type { Fail, HandlerGroup } from './types.ts';

function addTicket(k: MockKernel, project: string, title: string, body: string, effort: TicketDetail['effort']): TicketDetail {
  const s = k.state;
  const key = s.projects.find((p) => p.id === project)?.key ?? 'REQ';
  const t = ticketFromSeed({ id: nextId(s, key, 40), project, title, stage: 'asked', column: 'asked', who: null, minutes: 0, effort }, s);
  t.body = body;
  s.tickets.unshift(t);
  record(k, 'ticket.created', { actor: { kind: 'you' }, sentence: `You asked for ${title}.`, project, ticket: t.id, detail: null });
  refreshProjectCounts(k);
  return t;
}

/** The kernel's two refusals of what was typed. */
function unreadableWords(text: string): Fail | null {
  if (text.trim() === '') return fail(422, 'validation_failed', 'Some values are not right.', [{ key: 'text', message: 'This is needed.' }]);
  return text.length > 20000 ? fail(413, 'bad_request', 'That is bigger than what is accepted here.') : null;
}

export const request: HandlerGroup = [
  route('POST /drafts', (r, k) => {
    if (k.state.ext.get('scenario:intakeFails') === true) return fail(422, 'draft_failed', 'The Planner could not read that.');
    if (!k.state.projects.some((p) => p.id === r.body.project)) return fail(404, 'not_found', 'There is no such project.');
    const refused = unreadableWords(r.body.text);
    if (refused !== null) return refused;
    const planned = plan(k.state, r.body.project, r.body.text);
    // one part of what was asked repeats an open request: it is left out and named
    const d: Draft = k.state.ext.get('scenario:partDuplicate') === true && planned.state === 'ready' ? { ...planned, duplicate_of: { ticket: 'SITE-21', title: 'The old one' } } : planned;
    k.state.drafts.set(d.id, d);
    k.audit('draft.created', d.id, 'The Planner drafted a request.');
    return d;
  }),
  route('GET /drafts/{id}', (r, k) => k.state.drafts.get(r.params['id'] ?? '') ?? fail(404, 'not_found', 'There is no such draft.')),
  route('POST /drafts/{id}/revise', (r, k) => {
    const d = k.state.drafts.get(r.params['id'] ?? '');
    if (d === undefined) return fail(404, 'not_found', 'There is no such draft.');
    const refused = unreadableWords(r.body.text);
    if (refused !== null) return refused;
    const next: Draft = revise(k.state, d, r.body.text);
    k.state.drafts.set(next.id, next);
    return next;
  }),
  route('POST /drafts/{id}/start', (r, k) => {
    const d = k.state.drafts.get(r.params['id'] ?? '');
    if (d === undefined) return fail(404, 'not_found', 'There is no such draft.');
    if (d.state !== 'ready' || d.requests.length === 0) return fail(409, 'conflict', 'There is nothing to start yet.');
    const made = d.requests.map((q) => addTicket(k, d.project, q.title, q.summary, q.effort));
    k.state.drafts.delete(d.id);
    return { tickets: made.map(summaryOf), duplicates: [] };
  }),
  route('DELETE /drafts/{id}', (r, k) => {
    if (!k.state.drafts.delete(r.params['id'] ?? '')) return fail(404, 'not_found', 'There is no such draft.');
    return { removed: r.params['id'] ?? '' };
  }),
  route('POST /tickets', (r, k) => {
    if (!k.state.projects.some((p) => p.id === r.body.project)) return fail(404, 'not_found', 'There is no such project.');
    return summaryOf(addTicket(k, r.body.project, r.body.title, r.body.body, r.body.effort));
  }),
  route('GET /tickets/{id}', (r, k) => {
    const t = k.state.tickets.find((x) => x.id === r.params['id']);
    if (t === undefined) return fail(404, 'not_found', 'There is no such request.');
    return { ...t, needs_you: k.state.needsYou.filter((n) => n.ticket === t.id) };
  }),
  route('POST /tickets/{id}/cancel', (r, k) => {
    const t = k.state.tickets.find((x) => x.id === r.params['id']);
    if (t === undefined) return fail(404, 'not_found', 'There is no such request.');
    t.stage = 'cancelled';
    t.column = null;
    t.waiting_on_you = null;
    t.note = null;
    for (const n of k.state.needsYou.filter((x) => x.ticket === t.id)) dropNeeds(k, n.id);
    record(k, 'ticket.cancelled', { actor: { kind: 'you' }, sentence: `You cancelled ${t.title}.`, project: t.project, ticket: t.id, detail: null });
    refreshProjectCounts(k);
    return { ticket: summaryOf(t) };
  }),
  route('POST /tickets/{id}/restart', (r, k) => {
    const t = k.state.tickets.find((x) => x.id === r.params['id']);
    if (t === undefined) return fail(404, 'not_found', 'There is no such request.');
    t.stage = 'writing';
    t.column = 'building';
    t.waiting_on_you = null;
    t.note = null;
    t.who = role('implement');
    t.since = iso(k.state, 0);
    if (r.body.change !== undefined && r.body.change !== '') t.body = `${t.body}\n${r.body.change}`;
    for (const n of k.state.needsYou.filter((x) => x.ticket === t.id && x.kind === 'stuck')) dropNeeds(k, n.id);
    record(k, 'ticket.restarted', { actor: { kind: 'you' }, sentence: `You asked for ${t.title} to be tried again.`, project: t.project, ticket: t.id, detail: null });
    refreshProjectCounts(k);
    return summaryOf(t);
  }),
  route('POST /tickets/{id}/undo', (r, k) => {
    const t = k.state.tickets.find((x) => x.id === r.params['id']);
    if (t === undefined) return fail(404, 'not_found', 'There is no such request.');
    if (t.stage !== 'published') return fail(409, 'conflict', 'Only a published change can be undone.');
    const back = addTicket(k, t.project, `Undo: ${t.title}`, `Reverts ${t.merged_commit ?? 'the change'}.`, 'small');
    t.undo = { available: false, filed: back.id };
    return { ticket: summaryOf(back) };
  }),
];
