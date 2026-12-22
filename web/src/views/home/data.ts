// Reading and grouping what Home shows. Pure functions where possible, so the tests can feed them.
import type { ApiClient } from '../../api/client.ts';
import type { ActivityLine, Actor, BoardColumn, Id, NeedsYouItem, Page, TicketSummary } from '../../api/types.ts';

export const COLUMNS: readonly BoardColumn[] = ['asked', 'building', 'checking', 'ready_for_you', 'done_today'];

const PAGE = 200;
const MAX_PAGES = 10;

/** Reads every page of a list (a heavy board has more than one). Stops at a sensible limit. */
export async function readAll<T>(page: (after: string | undefined) => Promise<Page<T>>): Promise<T[]> {
  const out: T[] = [];
  let after: string | undefined;
  for (let i = 0; i < MAX_PAGES; i++) {
    const p = await page(after);
    out.push(...p.items);
    if (p.next === null) break;
    after = p.next;
  }
  return out;
}

export function readTickets(client: ApiClient, project: Id | null, signal: AbortSignal): Promise<TicketSummary[]> {
  return readAll((after) => client.call('GET /tickets', { query: { ...(project === null ? {} : { project }), limit: PAGE, after }, signal }));
}

export function readNeeds(client: ApiClient, project: Id | null, signal: AbortSignal): Promise<NeedsYouItem[]> {
  return readAll((after) => client.call('GET /needs-you', { query: { ...(project === null ? {} : { project }), limit: PAGE, after }, signal }));
}

export interface ActivityPage {
  lines: ActivityLine[];
  next: string | null;
}

export async function readActivity(client: ApiClient, project: Id | null, ticket: Id | null, signal: AbortSignal, after?: string): Promise<ActivityPage> {
  const p = await client.call('GET /activity', {
    query: { ...(project === null ? {} : { project }), ...(ticket === null ? {} : { ticket }), limit: 50, after },
    signal,
  });
  return { lines: p.items, next: p.next };
}

export type Grouped = Record<BoardColumn, TicketSummary[]>;

function rank(t: TicketSummary): number {
  return t.waiting_on_you === 'stuck' ? 0 : t.waiting_on_you !== null ? 1 : 2;
}

/** Puts each request in its column. Ones that need the person come first; then the oldest first; Done today newest first. */
export function groupByColumn(tickets: readonly TicketSummary[]): Grouped {
  const out: Grouped = { asked: [], building: [], checking: [], ready_for_you: [], done_today: [] };
  for (const t of tickets) {
    if (t.column !== null) out[t.column].push(t);
  }
  for (const c of COLUMNS) {
    if (c === 'done_today') out[c].sort((a, b) => (b.published_at ?? b.since).localeCompare(a.published_at ?? a.since));
    else out[c].sort((a, b) => rank(a) - rank(b) || a.since.localeCompare(b.since));
  }
  return out;
}

export function actorName(actor: Actor | null): string | null {
  if (actor === null) return null;
  switch (actor.kind) {
    case 'role':
      return actor.name;
    case 'you':
      return null;
    case 'mandalia':
      return null;
  }
}

export function lowerFirst(text: string): string {
  return text.charAt(0).toLowerCase() + text.slice(1);
}
