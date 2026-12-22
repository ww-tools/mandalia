// The drawing's sample content: three projects, eighteen requests across the columns (the drawing's counts:
// six asked, four building, two checking, one ready for you, five done today), needs-you items of each kind,
// Activity lines and a usage meter. Deterministic.
import type {
  ActivityLine,
  Actor,
  AttemptSummary,
  BoardColumn,
  CriterionResult,
  Effort,
  NeedsYouItem,
  Project,
  RoleId,
  RoleName,
  Stage,
  TicketDetail,
  TimelineEntry,
} from '../types.ts';
import { buildSchema, defaultValues } from './schema.ts';
import { seedExtra } from './seed-extra.ts';
import { MOCK_NOW } from './state.ts';
import type { MockState } from './state.ts';

const ROLE_NAMES: Record<RoleId, RoleName> = {
  intake: 'Planner',
  onboard: 'Project setup',
  implement: 'Builder',
  review: 'Reviewer',
  diagnose: 'Troubleshooter',
  perform: 'Task worker',
};

export const role = (id: RoleId): Actor => ({ kind: 'role', role: id, name: ROLE_NAMES[id] });

const ago = (state: { now: Date }, minutes: number): string => new Date(state.now.getTime() - minutes * 60000).toISOString();

interface TicketSeed {
  id: string;
  project: string;
  title: string;
  stage: Stage;
  column: BoardColumn;
  who: RoleId | null;
  minutes: number;
  note?: string;
  waiting?: 'question' | 'todo' | 'approval' | 'stuck';
  effort?: Effort;
  published?: boolean;
}

const PROJECT_NAMES: Record<string, string> = { 'my-site': 'my-site', 'shop-api': 'shop-api', docs: 'docs' };

const TICKETS: TicketSeed[] = [
  { id: 'SHOP-21', project: 'shop-api', title: 'Prices in two currencies', stage: 'needs_you', column: 'asked', who: 'intake', minutes: 23, note: 'The Planner has a question for you', waiting: 'question' },
  { id: 'SITE-31', project: 'my-site', title: 'Add a search box to the blog', stage: 'asked', column: 'asked', who: null, minutes: 40 },
  { id: 'SHOP-22', project: 'shop-api', title: 'Export orders as a spreadsheet', stage: 'asked', column: 'asked', who: null, minutes: 55 },
  { id: 'DOCS-12', project: 'docs', title: 'Write the install guide for Linux', stage: 'asked', column: 'asked', who: null, minutes: 70 },
  { id: 'SITE-32', project: 'my-site', title: 'Dark colours for the blog', stage: 'asked', column: 'asked', who: null, minutes: 90 },
  { id: 'SHOP-23', project: 'shop-api', title: 'Show stock on the product page', stage: 'asked', column: 'asked', who: null, minutes: 120 },
  { id: 'DOCS-9', project: 'docs', title: 'Search index for the docs', stage: 'stuck', column: 'building', who: 'implement', minutes: 14, note: 'Stuck after three tries', waiting: 'stuck', effort: 'large' },
  { id: 'SITE-27', project: 'my-site', title: 'Contact form with a spam check', stage: 'writing', column: 'building', who: 'implement', minutes: 12 },
  { id: 'SHOP-17', project: 'shop-api', title: 'Refund endpoint', stage: 'writing', column: 'building', who: 'implement', minutes: 31, effort: 'large' },
  { id: 'DOCS-10', project: 'docs', title: 'Rewrite the getting-started page', stage: 'writing', column: 'building', who: 'implement', minutes: 8, effort: 'small' },
  { id: 'SHOP-15', project: 'shop-api', title: 'Faster product list', stage: 'reviewing', column: 'checking', who: 'review', minutes: 5 },
  { id: 'SHOP-16', project: 'shop-api', title: 'Fix the date format in invoices', stage: 'checking', column: 'checking', who: 'implement', minutes: 19, note: 'sent back once', effort: 'small' },
  { id: 'SITE-26', project: 'my-site', title: 'New header colours', stage: 'needs_you', column: 'ready_for_you', who: null, minutes: 9, note: 'Waiting for your yes', waiting: 'approval' },
  { id: 'SHOP-12', project: 'shop-api', title: 'Faster tests', stage: 'published', column: 'done_today', who: null, minutes: 9, published: true, effort: 'small' },
  { id: 'SITE-22', project: 'my-site', title: 'Favicon', stage: 'published', column: 'done_today', who: null, minutes: 94, published: true, effort: 'small' },
  { id: 'DOCS-7', project: 'docs', title: 'Typo sweep', stage: 'published', column: 'done_today', who: null, minutes: 239, published: true, effort: 'small' },
  { id: 'SHOP-11', project: 'shop-api', title: 'Order emails in plain text', stage: 'published', column: 'done_today', who: null, minutes: 264, published: true },
  { id: 'SITE-21', project: 'my-site', title: 'Footer links', stage: 'published', column: 'done_today', who: null, minutes: 352, published: true, effort: 'small' },
];

function timelineFor(s: TicketSeed, state: { now: Date }): TimelineEntry[] {
  const t = (m: number, actor: Actor, sentence: string, i: number): TimelineEntry => ({ seq: i, at: ago(state, m), actor, sentence, step: null, attempt: null });
  const out: TimelineEntry[] = [t(s.minutes + 6, { kind: 'you' }, 'You asked for this.', 1), t(s.minutes + 5, role('intake'), 'turned it into a request.', 2)];
  if (s.stage !== 'asked') out.push(t(s.minutes + 2, role('implement'), 'started writing it on its own branch.', 3));
  if (s.stage === 'reviewing' || s.stage === 'published' || s.column === 'ready_for_you') out.push(t(s.minutes + 1, role('review'), 'checked the change. Nothing blocks it.', 4));
  if (s.published) out.push(t(s.minutes, { kind: 'you' }, 'You approved it. It was published to the project.', 5));
  return out;
}

function attemptsFor(s: TicketSeed, state: { now: Date }): AttemptSummary[] {
  if (s.stage === 'asked' || s.stage === 'needs_you' && s.column === 'asked') return [];
  const n = s.stage === 'stuck' ? 3 : 1;
  return Array.from({ length: n }, (_, i) => ({
    id: `${s.id}-A${i + 1}`,
    ticket: s.id,
    run: `RUN-${s.id}`,
    step: `${s.id}-implement`,
    number: i + 1,
    role: 'Builder' as const,
    state: s.stage === 'stuck' ? ('failed' as const) : s.stage === 'writing' ? ('running' as const) : ('succeeded' as const),
    started_at: ago(state, s.minutes + 4 - i),
    ended_at: s.stage === 'writing' ? null : ago(state, s.minutes + 1 - i),
    cost: { amount: 0.4 + i * 0.2, currency: 'USD' },
    summary: s.stage === 'stuck' ? 'The index build failed at the same step.' : 'Wrote the change and ran the tests.',
  }));
}

function criteriaFor(s: TicketSeed): CriterionResult[] {
  const done = s.stage === 'published' || s.column === 'ready_for_you';
  const result = done ? ({ state: 'passed', evidence: '212 passed, 0 failed' } as const) : ({ state: 'not_run' } as const);
  return [
    { id: `${s.id}-c1`, sentence: 'The change does what the request says.', kind: 'judgement', detail: 'The Reviewer reads the change against the request.', result: done ? { state: 'passed', evidence: null } : { state: 'not_run' } },
    { id: `${s.id}-c2`, sentence: 'All the project\'s tests still pass.', kind: 'command', detail: 'npm test', result },
  ];
}

const STAGE_SENTENCE: Record<Stage, string> = {
  asked: 'Waiting for a worker to pick it up.',
  writing: 'The Builder is writing the change.',
  checking: 'Checks are running. If one fails, the Builder tries again.',
  reviewing: 'The Reviewer is reading the change.',
  published: 'It is published to the project.',
  needs_you: 'It is waiting for you.',
  stuck: 'It is stuck. Three tries did not work.',
  cancelled: 'It was cancelled.',
};

export function ticketFromSeed(s: TicketSeed, state: { now: Date }): TicketDetail {
  const done = s.stage === 'published';
  return {
    id: s.id,
    project: s.project,
    project_name: PROJECT_NAMES[s.project] ?? s.project,
    kind: 'change',
    title: s.title,
    stage: s.stage,
    column: s.column,
    effort: s.effort ?? 'standard',
    who: s.who === null ? null : role(s.who),
    since: ago(state, s.minutes),
    note: s.note ?? null,
    waiting_on_you: s.waiting ?? null,
    published_at: done ? ago(state, s.minutes) : null,
    body: `${s.title}.`,
    plain_summary: done ? `${s.title} is done and published. The project's tests still pass.` : s.column === 'ready_for_you' ? 'Built and checked, and nothing blocks it. It changes three files.' : null,
    stage_sentence: STAGE_SENTENCE[s.stage],
    timeline: timelineFor(s, state),
    attempts: attemptsFor(s, state),
    cost: { amount: 0.6, currency: 'USD' },
    merged_commit: done ? 'a1b2c3d' : null,
    criteria: criteriaFor(s),
    try_it: done && s.project === 'my-site' ? { url: 'http://localhost:3000/' } : null,
    undo: done ? { available: true } : { available: false, reason: 'It is not published yet.' },
    needs_you: [],
    deps: [],
    run: s.stage === 'asked' ? null : `RUN-${s.id}`,
  };
}

const PROJECTS: Project[] = [
  { id: 'my-site', name: 'my-site', key: 'SITE', source: { kind: 'folder', path: 'C:\\Users\\you\\code\\my-site' }, folder: 'C:\\Users\\you\\code\\my-site', existing_folder: true, default_branch: 'main', onboarding: 'accepted', has_checks: true, warnings: [], counts: { requests_open: 0, needs_you: 0 } },
  { id: 'shop-api', name: 'shop-api', key: 'SHOP', source: { kind: 'address', url: 'https://github.com/you/shop-api.git' }, folder: 'C:\\Users\\you\\mandalia\\shop-api', existing_folder: false, default_branch: 'main', onboarding: 'accepted', has_checks: true, warnings: [], counts: { requests_open: 0, needs_you: 0 } },
  { id: 'docs', name: 'docs', key: 'DOCS', source: { kind: 'starter', starter: 'documentation' }, folder: 'C:\\Users\\you\\mandalia\\docs', existing_folder: false, default_branch: 'main', onboarding: 'accepted', has_checks: false, warnings: [], counts: { requests_open: 0, needs_you: 0 } },
];

function needsYouFor(state: { now: Date }): NeedsYouItem[] {
  const base = (id: string, project: string, ticket: string | null, title: string | null, minutes: number) => ({
    id,
    project,
    project_name: PROJECT_NAMES[project] ?? project,
    ticket,
    ticket_title: title,
    asked_at: ago(state, minutes),
  });
  return [
    {
      ...base('NY-1', 'my-site', 'SITE-26', 'New header colours', 9),
      kind: 'approval',
      step: 'SITE-26-approve',
      summary: 'Built and checked, and nothing blocks it. It changes three files. It is published only when you say so.',
      files_changed: 3,
      buttons: [
        { action: 'approve', label: 'Approve', recommended: true },
        { action: 'show_change', label: 'Show the change', recommended: false },
        { action: 'ask_for_changes', label: 'Ask for changes', recommended: false },
      ],
    },
    {
      ...base('Q-1', 'shop-api', 'SHOP-21', 'Prices in two currencies', 23),
      kind: 'question',
      text: 'Which currency should prices be shown in?',
      asker: role('intake'),
      buttons: [
        { action: 'answer', option: 'usd', label: 'US dollars', recommended: true, effect: 'Prices stay in dollars. Euros can be added later.' },
        { action: 'answer', option: 'both', label: 'Both, side by side', recommended: false, effect: 'Every price shows dollars and euros. This is a larger change.' },
        { action: 'answer', option: 'eur', label: 'Euros', recommended: false, effect: 'Prices change to euros everywhere.' },
      ],
      if_nothing: { option: 'usd', label: 'US dollars are used', on: '2026-12-24T09:00:00.000Z' },
    },
    {
      ...base('ST-1', 'docs', 'DOCS-9', 'Search index for the docs', 14),
      kind: 'stuck',
      tried: ['The index build failed three times.', 'Each try stopped at the same step.', 'The cause has been found: a setting the build needs is missing.'],
      cause: 'A setting the build needs is missing.',
      buttons: [
        { action: 'try_again', label: 'Try again', recommended: true },
        { action: 'change_request', label: 'Change the request', recommended: false },
        { action: 'cancel', label: 'Cancel it', recommended: false },
      ],
    },
    {
      ...base('TD-1', 'shop-api', null, null, 180),
      kind: 'todo',
      text: 'Add the shop logo to the project. Only you have the file.',
      buttons: [
        { action: 'todo_done', label: 'I did it', recommended: true },
        { action: 'todo_skip', label: 'Skip it for now', recommended: false },
      ],
    },
  ];
}

interface LineSeed {
  m: number;
  actor: RoleId | null;
  sentence: string;
  project: string;
  ticket: string | null;
  detail?: ActivityLine['detail'];
}

const LINES: LineSeed[] = [
  { m: 2, actor: 'review', sentence: 'finished checking New header colours on my-site. Nothing blocks it.', project: 'my-site', ticket: 'SITE-26', detail: { kind: 'change', summary: 'Three files changed.', files: [{ path: 'src/styles/header.css', added: 12, removed: 4 }, { path: 'src/components/Header.tsx', added: 3, removed: 3 }, { path: 'src/theme.ts', added: 6, removed: 2 }] } },
  { m: 6, actor: 'implement', sentence: 'ran the tests in my-site.', project: 'my-site', ticket: 'SITE-27', detail: { kind: 'command', command: 'npm test', output: '212 passed, 0 failed, 41 s' } },
  { m: 9, actor: null, sentence: 'Faster tests on shop-api was published. You approved it at 14:51.', project: 'shop-api', ticket: 'SHOP-12', detail: { kind: 'change', summary: 'Two files changed.', files: [{ path: 'package.json', added: 1, removed: 1 }, { path: 'test/setup.js', added: 8, removed: 20 }] } },
  { m: 15, actor: 'diagnose', sentence: 'read the three failed builds of Search index on docs. The cause is a missing setting.', project: 'docs', ticket: 'DOCS-9', detail: { kind: 'file', path: 'build/search.log', change: 'Read three build logs.' } },
  { m: 23, actor: 'intake', sentence: 'has a question about Prices in two currencies on shop-api.', project: 'shop-api', ticket: 'SHOP-21' },
  { m: 28, actor: 'implement', sentence: 'started Rewrite the getting-started page on docs, on its own branch.', project: 'docs', ticket: 'DOCS-10', detail: { kind: 'command', command: 'git checkout -b mandalia/DOCS-10', output: null } },
  { m: 34, actor: 'review', sentence: 'sent Fix the date format in invoices back to the Builder.', project: 'shop-api', ticket: 'SHOP-16' },
  { m: 41, actor: 'implement', sentence: 'started Refund endpoint on shop-api.', project: 'shop-api', ticket: 'SHOP-17', detail: { kind: 'command', command: 'git checkout -b mandalia/SHOP-17', output: null } },
  { m: 52, actor: 'intake', sentence: 'turned your words into the request Add a search box to the blog.', project: 'my-site', ticket: 'SITE-31' },
  { m: 64, actor: null, sentence: 'You asked for Show stock on the product page.', project: 'shop-api', ticket: 'SHOP-23' },
  { m: 94, actor: null, sentence: 'Favicon on my-site was published. You approved it at 13:28.', project: 'my-site', ticket: 'SITE-22' },
  { m: 239, actor: null, sentence: 'Typo sweep on docs was published. You approved it at 11:03.', project: 'docs', ticket: 'DOCS-7' },
];

export function createState(): MockState {
  const state = build();
  seedExtra(state);
  return state;
}

function build(): MockState {
  const now = new Date(MOCK_NOW);
  const schema = buildSchema();
  const tickets = TICKETS.map((s) => ticketFromSeed(s, { now }));
  const needsYou = needsYouFor({ now });
  for (const n of needsYou) tickets.find((t) => t.id === n.ticket)?.needs_you.push(n);
  const projects = PROJECTS.map((p) => ({ ...p, counts: { requests_open: tickets.filter((t) => t.project === p.id && t.stage !== 'published' && t.stage !== 'cancelled').length, needs_you: needsYou.filter((n) => n.project === p.id).length } }));
  const activity: ActivityLine[] = LINES.map((l, i) => ({
    seq: 1000 - i,
    at: ago({ now }, l.m),
    actor: l.actor === null ? null : role(l.actor),
    sentence: l.sentence,
    project: l.project,
    project_name: PROJECT_NAMES[l.project] ?? l.project,
    ticket: l.ticket,
    detail: l.detail ?? null,
  }));
  return {
    now,
    paused: false,
    firstRun: false,
    instance: { name: 'home', version: '0.4.0', engine_digest: 'sha256:7d1c0f5b3a9e44b2c6d8e0a1f2b3c4d5e6f708192a3b4c5d6e7f8091a2b3c4d5', settings_fingerprint: 'f3a9c1d27b40' },
    projects,
    tickets,
    needsYou,
    activity,
    drafts: new Map(),
    onboard: new Map(),
    manifests: new Map(),
    config: {
      schema,
      version: 7,
      values: defaultValues(schema),
      locked: { 'instance.port': 'It is set by the environment this was started in.' },
      history: [
        { version: 7, at: '2026-12-21T09:12:00.000Z', who: 'you', summary: 'Changed Publishing.', changes: [{ key: 'policy.merge', label: 'Publishing', from: 'auto', to: 'approval' }], current: true },
        { version: 6, at: '2026-12-20T18:40:00.000Z', who: 'you', summary: 'Changed Workers at once.', changes: [{ key: 'limits.max_parallel', label: 'Workers at once', from: 3, to: 4 }], current: false },
      ],
    },
    personal: {
      you: { name: 'Wren', greeting: true },
      look: { colours: 'pink-and-cream', light: 'day', typefaces: 'averia', text_size: 'regular', rows: 'roomy', movement: 'system', contrast: 'usual', paper_grain: true },
      notice: { when_needed: 'notice', quiet_from: '', quiet_until: '' },
      activity: { detail: 'plain' },
      home: { landing: 'all-projects', activity_shown: true, hidden_views: [] },
      formats: { clock: 'system', week_starts: 'system', date: 'system', currency_sign: 'system' },
    },
    secrets: [
      { name: 'runtime.main.api_key', label: 'AI provider key', kind: 'api_key', set: true, last_tested: { at: '2026-12-21T09:00:00.000Z', ok: true, message: 'The provider accepted it.' }, expires_at: null, revoke_hint: { page: 'the provider\'s account page', menu_path: 'Account, Keys' } },
      { name: 'forge.github.token', label: 'Code host access', kind: 'token', set: false, last_tested: null, expires_at: null, revoke_hint: { page: 'the code host\'s settings page', menu_path: 'Settings, Developer, Tokens' } },
    ],
    badSecrets: new Set(),
    setup: {
      first_run: false,
      steps: [
        { id: 'runtime', optional: true, status: { state: 'done', summary: 'One AI provider is connected.' } },
        { id: 'forge', optional: true, status: { state: 'skipped' } },
        { id: 'runners', optional: false, status: { state: 'done', summary: 'The worker on this computer is ready.' } },
        { id: 'project', optional: true, status: { state: 'done', summary: 'Three projects are added.' } },
        { id: 'prove', optional: false, status: { state: 'done', summary: 'The test run passed.' } },
      ],
      current: null,
      accounts: [{ id: 'main', option: 'claude-code.api_key', provider: 'The provider\'s API', mode: 'api_key', probe: { ok: true, identity: 'you@example.com', models: ['small-model', 'large-model'], meter: 'window', missing: [], message: 'The provider accepted it.' }, proposed: { small: 'small-model', standard: 'large-model', large: 'large-model', reviewer: 'large-model' }, models_checked: true, standing: { state: 'ok' } }],
      programs: [{ name: 'claude-code', version: '2.1.352', size_bytes: 240_000_000, state: 'installed' }],
      sign_ins: [],
      prove: { state: 'passed', summary: 'One request went from asked to published.' },
    },
    runs: [],
    services: [],
    schedules: [],
    incidents: [],
    workers: [],
    modules: [],
    backups: [],
    upgrade: { state: 'idle', checked_at: null },
    usage: [{ account: 'main', label: 'AI provider, this week', unit: { kind: 'percent', used_percent: 62 }, resets_at: '2026-12-25T00:00:00.000Z' }],
    spending: { spent: 3.1, limit: 10, currency: 'USD' },
    banners: [],
    events: [],
    seq: 2000,
    counters: new Map(),
    ext: new Map(),
  };
}
