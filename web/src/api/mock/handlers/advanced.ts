// The Advanced views: runs, attempts, services, schedules, metrics, incidents, workers.
// Owned by the advanced view. The shared seed (seed-extra.ts) has a small version of these lists; `seedRich` replaces
// them with a fuller one, for the tests of the Advanced views and for anyone who wants to look at every state.
import { iso, nextId } from '../state.ts';
import type { MockState } from '../state.ts';
import { fail, paginate, route } from './types.ts';
import type { MockKernel } from '../kernel.ts';
import type { HandlerGroup } from './types.ts';
import type { AttemptSummary, Incident, RunDetail, RunState, ScheduleInfo, ServiceInfo, StepState, StepSummary, TicketDetail, Worker } from '../../types.ts';

function summarise<T extends { steps: unknown }>(run: T): Omit<T, 'steps'> {
  const copy: Partial<T> = { ...run };
  delete copy.steps;
  return copy as Omit<T, 'steps'>;
}

function stepsFor(ticket: TicketDetail, runState: RunState): StepSummary[] {
  const implement = ticket.attempts.map((a) => a.id);
  const done = ticket.stage === 'published' || ticket.column === 'ready_for_you';
  const checking = ticket.stage === 'checking' || ticket.stage === 'reviewing' || done;
  const reviewing = ticket.stage === 'reviewing' || done;
  const writeState: StepState = ticket.stage === 'writing' ? 'running' : ticket.stage === 'stuck' ? 'failed' : 'succeeded';
  const approval = ticket.waiting_on_you === 'approval';
  const base = (name: string, executor: string, state: StepState, needs: string[], attempts: string[]): StepSummary => ({
    id: `${ticket.id}-${name}`,
    run: `RUN-${ticket.id}`,
    ticket: ticket.id,
    name,
    executor,
    state,
    needs,
    attempts,
  });
  const steps: StepSummary[] = [
    base('implement', 'agent: Builder', writeState, [], implement),
    base('check', 'command: project checks', checking ? (ticket.stage === 'checking' ? 'running' : 'succeeded') : 'pending', [`${ticket.id}-implement`], []),
    base('review', 'agent: Reviewer', reviewing ? (ticket.stage === 'reviewing' ? 'running' : 'succeeded') : 'pending', [`${ticket.id}-check`], []),
    base('approve', 'approval', approval ? 'ready' : ticket.stage === 'published' ? 'succeeded' : 'pending', [`${ticket.id}-review`], []),
    base('publish', 'command: publish to the project', ticket.stage === 'published' ? 'succeeded' : 'pending', [`${ticket.id}-approve`], []),
  ];
  return runState === 'failed' ? steps.map((s) => (s.state === 'pending' ? { ...s, state: 'skipped' as const } : s)) : steps;
}

/** Replaces runs, services, schedules, problems, workers and the upgrade state with the fuller set. */
export function seedRich(k: MockKernel): void {
  const s: MockState = k.state;
  s.runs = [];

  for (const ticket of s.tickets) {
    if (ticket.run === null) continue;
    const state: RunState = ticket.stage === 'published' ? 'succeeded' : ticket.stage === 'stuck' ? 'failed' : ticket.waiting_on_you === 'approval' ? 'waiting' : 'running';
    const run: RunDetail = {
      id: ticket.run,
      project: ticket.project,
      pipeline: 'change',
      ticket: ticket.id,
      state,
      started_at: ticket.attempts[0]?.started_at ?? ticket.since,
      ended_at: state === 'succeeded' || state === 'failed' ? (ticket.published_at ?? ticket.attempts[ticket.attempts.length - 1]?.ended_at ?? null) : null,
      steps: stepsFor(ticket, state),
    };
    s.runs.push(run);
  }
  s.runs.push({
    id: 'RUN-401',
    project: 'my-site',
    pipeline: 'nightly-backup',
    ticket: null,
    state: 'succeeded',
    started_at: iso(s, 700),
    ended_at: iso(s, 695),
    steps: [{ id: 'RUN-401-copy', run: 'RUN-401', ticket: null, name: 'copy', executor: 'command: copy the project folder', state: 'succeeded', needs: [], attempts: [] }],
  });

  s.services = [
    { id: 'svc-site', project: 'my-site', name: 'Preview of my-site', enabled: true, route: '/svc/my-site/', port: 3000, status: { state: 'running', since: iso(s, 300) } },
    { id: 'svc-api', project: 'shop-api', name: 'Shop API', enabled: true, route: '/svc/shop-api/', port: 4000, status: { state: 'failing', restarts_last_hour: 4, reason: 'It exits as soon as it starts: the database is not reachable.' } },
    { id: 'svc-docs', project: 'docs', name: 'Docs preview', enabled: false, route: '/svc/docs/', port: 4100, status: { state: 'stopped' } },
  ] satisfies ServiceInfo[];

  s.schedules = [
    { id: 'sch-night', project: 'my-site', name: 'nightly-backup', cron: '0 3 * * *', when: 'Every night at 3', enabled: true, overlap: 'skip', catch_up: 'one', last_run: { at: iso(s, 700), state: 'succeeded', run: 'RUN-401' }, next_at: new Date(s.now.getTime() + 11 * 3600_000).toISOString() },
    { id: 'sch-week', project: 'docs', name: 'weekly-link-check', cron: '0 6 * * 1', when: 'Every Monday at 6', enabled: false, overlap: 'queue', catch_up: 'none', last_run: null, next_at: null },
  ] satisfies ScheduleInfo[];

  s.incidents = [
    { id: 'INC-1', project: 'shop-api', ticket: 'DOCS-9', summary: 'A worker stopped answering while it was checking a change.', cause: 'The worker lost its connection and its lease ran out.', key: null, status: { state: 'open', opened_at: iso(s, 40) }, replayable: true },
    { id: 'INC-2', project: null, ticket: null, summary: 'A setting was refused by the kernel and was undone.', cause: 'limits.max_parallel was set higher than the workers can serve.', key: 'limits.max_parallel', status: { state: 'cleared', opened_at: iso(s, 1500), cleared_at: iso(s, 1490), by: 'mandalia' }, replayable: false },
  ] satisfies Incident[];

  s.workers = [
    { id: 'wk-1', name: 'This computer', builtin: true, labels: ['linux', 'docker'], capacity: 2, used: 1, state: 'busy', last_seen: iso(s, 0) },
    { id: 'wk-2', name: 'Spare laptop', builtin: false, labels: ['linux'], capacity: 1, used: 0, state: 'offline', last_seen: iso(s, 190) },
  ] satisfies Worker[];
  s.upgrade = { state: 'available', version: '0.4.0', notes: 'Faster checks and a clearer upgrade page.', needs_approval: true };
}

function attemptOf(k: MockKernel, id: string | undefined): AttemptSummary | undefined {
  return k.state.tickets.flatMap((t) => t.attempts).find((x) => x.id === id);
}

const LOG_LINES = ['$ npm test', '> running 212 tests', '212 passed, 0 failed, 41 s', 'the change is written to the branch', 'checks started'];

function setFailing(k: MockKernel, id: string, enabled: boolean): ServiceInfo | undefined {
  const svc = k.state.services.find((x) => x.id === id);
  if (svc === undefined) return undefined;
  svc.enabled = enabled;
  svc.status = enabled ? { state: 'running', since: k.state.now.toISOString() } : { state: 'stopped' };
  return svc;
}

/** Takes every one of these lists to nothing, as a new installation has them. */
export function clearAdvanced(k: MockKernel): void {
  const s: MockState = k.state;
  s.runs = [];
  s.services = [];
  s.schedules = [];
  s.incidents = [];
  s.workers = [];
}

export const advanced: HandlerGroup = [
  route('GET /runs', (r, k) => {
    return paginate(k.state.runs.map((run) => summarise(run)), r.query);
  }),
  route('GET /runs/{id}', (r, k) => {
    return k.state.runs.find((x) => x.id === r.params['id']) ?? fail(404, 'not_found', 'There is no such run.');
  }),
  route('POST /projects/{id}/pipelines/{pipeline}/start', (r, k) => {
    if (!k.state.projects.some((p) => p.id === r.params['id'])) return fail(404, 'not_found', 'There is no such project.');
    const run: RunDetail = { id: nextId(k.state, 'RUN', 500), project: r.params['id'] ?? '', pipeline: r.params['pipeline'] ?? '', ticket: null, state: 'running', started_at: k.state.now.toISOString(), ended_at: null, steps: [] };
    k.state.runs.unshift(run);
    return summarise(run);
  }),
  route('GET /attempts/{id}', (r, k) => {
    const a = attemptOf(k, r.params['id']);
    if (a === undefined) return fail(404, 'not_found', 'There is no such attempt.');
    return { ...a, step_name: 'implement', workspace: '/work/attempt', exit: a.state === 'running' ? null : { code: a.state === 'failed' ? 1 : 0 } };
  }),
  route('GET /attempts/{id}/log', (r, k) => {
    const a = attemptOf(k, r.params['id']);
    if (a === undefined) return fail(404, 'not_found', 'There is no such attempt.');
    // A running attempt grows by one line each time its log is read, then ends: this is what a live tail looks like.
    const key = `advanced.log.${a.id}`;
    const reads = Number(k.state.ext.get(key) ?? 0);
    const from = Number(r.query.get('from') ?? '0') || 0;
    if (a.state === 'running') k.state.ext.set(key, reads + 1);
    const shown = a.state === 'running' ? Math.min(LOG_LINES.length, 1 + reads) : 3;
    const text = LOG_LINES.slice(0, shown).map((l) => `${l}\n`).join('');
    const done = a.state !== 'running' || shown >= LOG_LINES.length;
    return { attempt: a.id, from, next: text.length, text: text.slice(from), done };
  }),
  route('GET /services', (r, k) => {
    return paginate(k.state.services, r.query);
  }),
  route('POST /services/{id}/enable', (r, k) => {
    return setFailing(k, r.params['id'] ?? '', true) ?? fail(404, 'not_found', 'There is no such service.');
  }),
  route('POST /services/{id}/disable', (r, k) => {
    return setFailing(k, r.params['id'] ?? '', false) ?? fail(404, 'not_found', 'There is no such service.');
  }),
  route('GET /schedules', (r, k) => {
    return paginate(k.state.schedules, r.query);
  }),
  route('POST /schedules/{id}/enable', (r, k) => {
    const s = k.state.schedules.find((x) => x.id === r.params['id']);
    if (s === undefined) return fail(404, 'not_found', 'There is no such schedule.');
    s.enabled = true;
    s.next_at = new Date(k.state.now.getTime() + 6 * 3600_000).toISOString();
    return s;
  }),
  route('POST /schedules/{id}/disable', (r, k) => {
    const s = k.state.schedules.find((x) => x.id === r.params['id']);
    if (s === undefined) return fail(404, 'not_found', 'There is no such schedule.');
    s.enabled = false;
    s.next_at = null;
    return s;
  }),
  route('POST /schedules/{id}/run', (r, k) => {
    const s = k.state.schedules.find((x) => x.id === r.params['id']);
    if (s === undefined) return fail(404, 'not_found', 'There is no such schedule.');
    const run: RunDetail = { id: nextId(k.state, 'RUN', 500), project: s.project, pipeline: s.name, ticket: null, state: 'running', started_at: k.state.now.toISOString(), ended_at: null, steps: [] };
    k.state.runs.unshift(run);
    s.last_run = { at: run.started_at ?? k.state.now.toISOString(), state: 'running', run: run.id };
    return summarise(run);
  }),
  route('GET /metrics', (_r, k) => {
    if (k.scenario === 'empty') {
      return { first_pass_rate: 0, attempts_per_change: 0, cost_per_merge: { amount: 0, currency: k.state.spending.currency }, queue_age_seconds: 0, flake_rate: 0, self_work_share: 0, usage_windows: [], by_brief_version: [], by_effort: [] };
    }
    return {
      first_pass_rate: 0.74,
      attempts_per_change: 1.6,
      cost_per_merge: { amount: 1.12, currency: k.state.spending.currency },
      queue_age_seconds: 1380,
      flake_rate: 0.02,
      self_work_share: 0.12,
      usage_windows: [{ account: 'main', label: 'AI provider, this week', used_percent: 62, resets_at: '2026-12-25T00:00:00.000Z', hold_at_percent: 80 }],
      by_brief_version: [
        { key: 'v12', first_pass_rate: 0.74, attempts_per_change: 1.6, cost_per_merge: { amount: 1.12, currency: 'USD' }, samples: 41 },
        { key: 'v11', first_pass_rate: 0.66, attempts_per_change: 1.9, cost_per_merge: { amount: 1.4, currency: 'USD' }, samples: 63 },
      ],
      by_effort: [
        { key: 'small', first_pass_rate: 0.85, attempts_per_change: 1.2, cost_per_merge: { amount: 0.4, currency: 'USD' }, samples: 18 },
        { key: 'standard', first_pass_rate: 0.72, attempts_per_change: 1.7, cost_per_merge: { amount: 1.2, currency: 'USD' }, samples: 19 },
        { key: 'large', first_pass_rate: 0.6, attempts_per_change: 2.4, cost_per_merge: { amount: 3.1, currency: 'USD' }, samples: 4 },
      ],
    };
  }),
  route('GET /incidents', (r, k) => {
    return paginate(k.state.incidents, r.query);
  }),
  route('POST /incidents/{id}/clear', (r, k) => {
    const i = k.state.incidents.find((x) => x.id === r.params['id']);
    if (i === undefined) return fail(404, 'not_found', 'There is no such problem.');
    i.status = { state: 'cleared', opened_at: i.status.opened_at, cleared_at: k.state.now.toISOString(), by: 'you' };
    k.state.banners = k.state.banners.filter((b) => !(b.kind === 'problem' && b.incident === i.id));
    k.audit('incident.cleared', i.id, `Problem ${i.id} was cleared.`);
    return i;
  }),
  route('GET /incidents/{id}/replay', (r, k) => {
    const i = k.state.incidents.find((x) => x.id === r.params['id']);
    if (i === undefined) return fail(404, 'not_found', 'There is no such problem.');
    if (!i.replayable) return fail(404, 'not_found', 'This problem has nothing to replay.');
    return {
      incident: i.id,
      steps: [
        { at: i.status.opened_at, sentence: 'The check step was leased to the worker on this computer.', detail: 'lease 90 s' },
        { at: i.status.opened_at, sentence: 'The worker stopped sending its heartbeat.', detail: 'last seen 3 min before' },
        { at: i.status.opened_at, sentence: 'The lease ran out and the step went back to ready.', detail: null },
      ],
    };
  }),
  route('GET /runners', (r, k) => {
    return paginate(k.state.workers, r.query);
  }),
  route('POST /runners/tokens', (_r, k) => ({ token: 'mock-token-shown-once', expires_at: new Date(k.state.now.getTime() + 3600_000).toISOString() })),

  // ---- diff, artifacts, heartbeat, doctor
  route('GET /tickets/{id}/diff', (r, k) => {
    const ticket = k.state.tickets.find((t) => t.id === r.params['id']);
    if (ticket === undefined) return fail(404, 'not_found', 'There is no such ticket.');
    if (ticket.attempts.length === 0) return { ticket: ticket.id, commit: null, files: [] };
    return {
      ticket: ticket.id,
      commit: ticket.merged_commit,
      files: [
        { path: 'src/header.css', added: 6, removed: 2, patch: '@@ -10,4 +10,8 @@\n-  color: #333;\n-  background: #fff;\n+  color: var(--ink);\n+  background: var(--paper);\n+  border-bottom: 1px solid var(--rule);\n' },
        { path: 'src/header.html', added: 1, removed: 1, patch: '@@ -3,1 +3,1 @@\n-<header class="top">\n+<header class="top top--warm">\n' },
      ],
    };
  }),
  route('GET /runs/{id}/artifacts', (r, k) => {
    const run = k.state.runs.find((x) => x.id === r.params['id']);
    if (run === undefined) return fail(404, 'not_found', 'There is no such run.');
    const first = run.steps[0];
    if (first === undefined || first.attempts.length === 0) return { run: run.id, artifacts: [] };
    return { run: run.id, artifacts: [{ step: first.id, name: 'test-report.txt', hash: 'sha256:9f2c41', size_bytes: 2048 }, { step: first.id, name: 'change.patch', hash: 'sha256:51ab07', size_bytes: 10240 }] };
  }),
  route('GET /heartbeat', (_r, k) => ({
    last_tick_at: iso(k.state, 0),
    tick_seconds: 5,
    phases: [
      { name: 'read the store', last_ms: 4, state: 'ok', last_at: iso(k.state, 0) },
      { name: 'lease steps to workers', last_ms: 12, state: 'ok', last_at: iso(k.state, 0) },
      { name: 'check the clock for schedules', last_ms: 2, state: 'ok', last_at: iso(k.state, 0) },
      { name: 'keep services running', last_ms: 380, state: 'slow', last_at: iso(k.state, 0) },
    ],
  })),
  route('GET /doctor', (_r, k) => {
    const repaired = k.state.ext.get('advanced.repaired') === true;
    return {
      checked_at: iso(k.state, 1),
      checks: [
        { id: 'store', label: 'The store opens and accepts a write', state: 'ok', message: 'It answered in 3 ms.', repair: null },
        { id: 'docker', label: 'The container engine answers', state: 'ok', message: 'It answered.', repair: null },
        repaired
          ? { id: 'stale-workspaces', label: 'No old workspaces are left behind', state: 'ok', message: 'Nothing is left behind.', repair: null }
          : { id: 'stale-workspaces', label: 'No old workspaces are left behind', state: 'warn', message: 'Three workspaces of finished attempts are still on disk.', repair: { effect: 'Removes the three workspaces. The attempts keep their logs.' } },
      ],
    };
  }),
  route('POST /doctor/{id}/repair', (r, k) => {
    if (r.params['id'] !== 'stale-workspaces') return fail(404, 'not_found', 'There is no such check.');
    if (k.state.ext.get('advanced.repairFails') === true) return fail(500, 'server_error', 'The repair did not finish.');
    k.state.ext.set('advanced.repaired', true);
    return { id: 'stale-workspaces', label: 'No old workspaces are left behind', state: 'ok', message: 'Nothing is left behind.', repair: null };
  }),
];
