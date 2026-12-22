// The mock kernel: seed content, scenarios, planner fixtures, validation, and that every endpoint is implemented.
// enforces: U4 (every error code can be shown), spec 11-app section 4 (a mock stands in for the kernel)
import { describe, expect, it } from 'vitest';
import { ApiClient } from '../client.ts';
import { ApiRequestError } from '../errors.ts';
import { ERROR_CODES } from '../types.ts';
import type { EndpointKey } from '../types.ts';
import { handlerGroups } from './handlers/registry.ts';
import { createMockKernel } from './kernel.ts';
import { allScenarioNames, isScenario } from './scenarios.ts';
import type { ScenarioName } from './scenarios.ts';

function mk(scenario: ScenarioName = 'default') {
  const kernel = createMockKernel({ scenario });
  let n = 0;
  const client = new ApiClient({ fetch: kernel.fetch, newKey: () => `k${++n}` });
  return { kernel, client };
}

const ENDPOINT_KEYS: EndpointKey[] = [
  'GET /status', 'POST /pause', 'POST /resume', 'GET /projects', 'GET /projects/{id}', 'POST /projects', 'DELETE /projects/{id}',
  'GET /folders', 'POST /projects/{id}/onboard', 'GET /projects/{id}/onboard', 'POST /projects/{id}/onboard/accept',
  'GET /projects/{id}/manifest', 'POST /projects/{id}/manifest', 'GET /tickets', 'GET /tickets/{id}', 'POST /tickets',
  'POST /tickets/{id}/cancel', 'POST /tickets/{id}/restart', 'POST /tickets/{id}/undo', 'POST /drafts', 'GET /drafts/{id}',
  'POST /drafts/{id}/revise', 'POST /drafts/{id}/start', 'DELETE /drafts/{id}', 'GET /needs-you', 'POST /questions/{id}/answer',
  'POST /approvals/{step}/decide', 'GET /activity', 'GET /config/schema', 'GET /config', 'PATCH /config', 'GET /config/history',
  'POST /config/history/{version}/restore', 'GET /personal', 'PATCH /personal', 'GET /secrets', 'PUT /secrets/{name}',
  'POST /secrets/{name}/test', 'DELETE /secrets/{name}', 'GET /roles', 'GET /themes', 'GET /modules', 'POST /modules/{id}/enable',
  'POST /modules/{id}/disable', 'GET /backups', 'POST /backups', 'POST /backups/{id}/restore', 'GET /about', 'POST /upgrade/check',
  'POST /upgrade/approve', 'GET /parity', 'GET /runs', 'GET /runs/{id}', 'POST /projects/{id}/pipelines/{pipeline}/start',
  'GET /attempts/{id}', 'GET /attempts/{id}/log', 'GET /services', 'POST /services/{id}/enable', 'POST /services/{id}/disable',
  'GET /schedules', 'POST /schedules/{id}/enable', 'POST /schedules/{id}/disable', 'POST /schedules/{id}/run', 'GET /metrics',
  'GET /incidents', 'POST /incidents/{id}/clear', 'GET /incidents/{id}/replay', 'GET /runners', 'POST /runners/tokens',
  'GET /setup', 'GET /catalogue', 'POST /setup/{step}', 'GET /tickets/{id}/diff', 'GET /runs/{id}/artifacts', 'GET /heartbeat',
  'GET /doctor', 'POST /doctor/{id}/repair', 'GET /code-host/repos', 'POST /restart',
];

describe('the mock kernel', () => {
  it('implements every endpoint of the contract, each in exactly one handler file', () => {
    const implemented = handlerGroups.flat().map((r) => r.key);
    expect(new Set(implemented).size).toBe(implemented.length);
    for (const key of ENDPOINT_KEYS) expect(implemented, key).toContain(key);
    expect(implemented.sort()).toEqual([...ENDPOINT_KEYS].sort());
  });

  it('is seeded with the drawing: three projects, eighteen requests in their columns, needs-you of each kind', async () => {
    const { client } = mk();
    const projects = await client.call('GET /projects');
    expect(projects.items.map((p) => p.name)).toEqual(['my-site', 'shop-api', 'docs']);
    const tickets = await client.call('GET /tickets', { query: { limit: 100 } });
    expect(tickets.items).toHaveLength(18);
    const by = (c: string) => tickets.items.filter((t) => t.column === c).length;
    expect([by('asked'), by('building'), by('checking'), by('ready_for_you'), by('done_today')]).toEqual([6, 4, 2, 1, 5]);
    const needs = await client.call('GET /needs-you');
    expect(needs.items.map((n) => n.kind).sort()).toEqual(['approval', 'question', 'stuck', 'todo']);
    const status = await client.call('GET /status');
    expect(status.counts.needs_you).toBe(4);
    expect(status.spending_today.spent.amount).toBe(3.1);
    expect(status.usage[0]?.unit).toEqual({ kind: 'percent', used_percent: 62 });
  });

  it('is deterministic: two kernels answer alike', async () => {
    const a = await mk().client.call('GET /activity');
    const b = await mk().client.call('GET /activity');
    expect(a).toEqual(b);
    expect(a.items.length).toBeGreaterThanOrEqual(12);
  });

  it('pages with a cursor', async () => {
    const { client } = mk();
    const first = await client.call('GET /activity', { query: { limit: 5 } });
    expect(first.items).toHaveLength(5);
    expect(first.next).toBe('5');
    const second = await client.call('GET /activity', { query: { limit: 5, after: first.next ?? '' } });
    expect(second.items[0]?.seq).toBeLessThan(first.items[4]?.seq ?? 0);
  });

  it('records what happens: approving publishes, and Activity and the stream say so', async () => {
    const { client, kernel } = mk();
    await client.call('POST /approvals/{step}/decide', { params: { step: 'SITE-26-approve' }, body: { approved: true } });
    const t = await client.call('GET /tickets/{id}', { params: { id: 'SITE-26' } });
    expect(t.stage).toBe('published');
    expect(t.column).toBe('done_today');
    expect(kernel.state.events.at(-1)?.type === 'audit' && kernel.state.events.at(-1)).toMatchObject({ kind: 'ticket.published' });
    const needs = await client.call('GET /needs-you');
    expect(needs.items.some((n) => n.kind === 'approval')).toBe(false);
  });

  it('pauses and resumes', async () => {
    const { client } = mk();
    expect((await client.call('POST /pause')).paused).toBe(true);
    expect((await client.call('POST /resume')).paused).toBe(false);
  });
});

describe('the planner', () => {
  const draft = (text: string) => {
    const { client } = mk();
    return client.call('POST /drafts', { body: { project: 'my-site', text } });
  };

  it('turns a clear request into one request with done-when lines', async () => {
    const d = await draft('Put the contact details in the footer of every page');
    expect(d.state).toBe('ready');
    if (d.state !== 'ready') return;
    expect(d.requests).toHaveLength(1);
    expect(d.requests[0]?.done_when.length).toBeGreaterThanOrEqual(2);
    expect(d.duplicate_of).toBeNull();
  });

  it('answers a vague request with a question, with a recommended answer', async () => {
    const d = await draft('make it better');
    expect(d.state).toBe('question');
    if (d.state !== 'question') return;
    expect(d.questions[0]?.options.length).toBeGreaterThanOrEqual(2);
    expect(d.questions[0]?.recommended).toBeDefined();
  });

  it('splits an oversized request into several, in order', async () => {
    const d = await draft('Redo the whole blog: add tags, add an archive page, and then move the comments to a new page');
    expect(d.state).toBe('ready');
    if (d.state !== 'ready') return;
    expect(d.requests.length).toBeGreaterThanOrEqual(3);
    expect(d.requests.map((r) => r.order)).toEqual(d.requests.map((_r, i) => i + 1));
  });

  it('finds a duplicate of a request already open', async () => {
    const d = await draft('Add a search box to the blog');
    expect(d.state).toBe('ready');
    if (d.state === 'ready') expect(d.duplicate_of?.ticket).toBe('SITE-31');
  });

  it('starts a draft: the requests appear as asked', async () => {
    const { client } = mk();
    const d = await client.call('POST /drafts', { body: { project: 'docs', text: 'Add a page that lists every setting and what it does' } });
    const started = await client.call('POST /drafts/{id}/start', { params: { id: d.id } });
    expect(started.tickets).toHaveLength(1);
    expect(started.tickets[0]?.column).toBe('asked');
  });

  it('can fail on request (scenario intakeFails)', async () => {
    const { client } = mk('intakeFails');
    const err = await client.call('POST /drafts', { body: { project: 'my-site', text: 'Add dark colours to the blog' } }).catch((e: unknown) => e);
    expect((err as ApiRequestError).code).toBe('draft_failed');
  });
});

describe('project setup', () => {
  it('proposes checks for a project that has them, and for one that has none', async () => {
    const { client } = mk();
    const a = await client.call('POST /projects/{id}/onboard', { params: { id: 'my-site' } });
    expect(a.state).toBe('ready');
    if (a.state === 'ready') {
      expect(a.checks.find((c) => c.id === 'tests')?.result).toEqual({ state: 'passes', summary: 'It ran and passed.' });
      expect(a.nothing_checks).toBe(false);
    }
    const b = await client.call('POST /projects/{id}/onboard', { params: { id: 'docs' } });
    if (b.state === 'ready') expect(b.nothing_checks).toBe(true);
  });

  it('fails for a project it cannot read, and says what it means', async () => {
    const { client } = mk();
    const p = await client.call('POST /projects', { body: { source: { kind: 'folder', path: 'C:\\Users\\you\\code\\broken-site' } } });
    const o = await client.call('POST /projects/{id}/onboard', { params: { id: p.id } });
    expect(o.state).toBe('failed');
  });

  it('lists folders by name, and refuses a folder that does not exist', async () => {
    const { client } = mk();
    const top = await client.call('GET /folders', { query: { path: '' } });
    expect(top.folders.map((f) => f.name)).toContain('Your folder');
    const code = await client.call('GET /folders', { query: { path: 'C:\\Users\\you\\code' } });
    expect(code.folders.map((f) => f.name)).toEqual(['blog', 'my-site', 'old-project', 'empty-notes', 'broken-site']);
    expect(code.parent).toBe('C:\\Users\\you');
    const err = await client.call('GET /folders', { query: { path: 'C:\\nowhere' } }).catch((e: unknown) => e);
    expect((err as ApiRequestError).code).toBe('folder_missing');
  });

  it('refuses a system folder, a folder already added, and a missing one', async () => {
    const { client } = mk();
    const code = async (path: string) => ((await client.call('POST /projects', { body: { source: { kind: 'folder', path } } }).catch((e: unknown) => e)) as ApiRequestError).code;
    expect(await code('C:\\Windows\\System32')).toBe('folder_not_allowed');
    expect(await code('C:\\Users\\you\\code\\my-site')).toBe('project_exists');
    expect(await code('C:\\Users\\you\\code\\gone')).toBe('folder_missing');
  });
});

describe('configuration', () => {
  it('serves a schema with every section and a label, help and default per field', async () => {
    const { client } = mk();
    const schema = await client.call('GET /config/schema');
    expect(schema.sections.map((s) => s.id)).toEqual(['general', 'folders', 'ai_provider', 'agents', 'code_host', 'spending', 'automation', 'workers', 'look', 'modules', 'backups', 'advanced', 'about']);
    for (const f of schema.fields) {
      expect(f.label, f.key).not.toBe('');
      expect(f.help, f.key).not.toBe('');
    }
    expect(schema.fields.find((f) => f.key === 'policy.merge')?.dangerous).not.toBeNull();
  });

  it('applies a valid change, bumps the version and records history', async () => {
    const { client } = mk();
    const r = await client.call('PATCH /config', { body: { version: 7, changes: { 'limits.max_parallel': 6 } } });
    expect(r.version).toBe(8);
    expect(r.values['limits.max_parallel']).toBe(6);
    const h = await client.call('GET /config/history');
    expect(h.items[0]?.summary).toMatch(/Workers at once/);
  });

  it('refuses a stale version, a bad value, a locked key and a file-only key', async () => {
    const { client } = mk();
    const fails = async (changes: Record<string, number | string>, version = 7) =>
      (await client.call('PATCH /config', { body: { version, changes } }).catch((e: unknown) => e)) as ApiRequestError;
    expect((await fails({ 'limits.max_parallel': 6 }, 3)).code).toBe('config_changed');
    expect((await fails({ 'limits.max_parallel': 0 })).problems[0]?.key).toBe('limits.max_parallel');
    expect((await fails({ 'instance.port': 8000 })).problems[0]?.message).toMatch(/set outside the app/);
    expect((await fails({ 'instance.data_dir': 'D:\\x' })).problems[0]?.message).toMatch(/cannot be moved/);
  });

  it('never gives a secret back', async () => {
    const { client, kernel } = mk();
    const s = await client.call('PUT /secrets/{name}', { params: { name: 'forge.github.token' }, body: 'ghp_example' });
    expect(s.set).toBe(true);
    expect(JSON.stringify(await client.call('GET /secrets'))).not.toContain('ghp_example');
    expect(JSON.stringify(kernel.state)).not.toContain('ghp_example');
    expect((await client.call('POST /secrets/{name}/test', { params: { name: 'forge.github.token' } })).ok).toBe(true);
  });
});

describe('scenarios', () => {
  it('has a name for the plain ones and for every error code', () => {
    const names = allScenarioNames();
    for (const c of ERROR_CODES) expect(names).toContain(`error:${c}`);
    expect(isScenario('busy')).toBe(true);
    expect(isScenario('error:paused')).toBe(true);
    expect(isScenario('error:made_up')).toBe(false);
  });

  it('empty has nothing', async () => {
    const { client } = mk('empty');
    expect((await client.call('GET /projects')).items).toEqual([]);
    expect((await client.call('GET /needs-you')).items).toEqual([]);
  });

  it('busy has many requests', async () => {
    const { client } = mk('busy');
    expect((await client.call('GET /tickets', { query: { limit: 500 } })).items.length).toBeGreaterThan(60);
  });

  it('firstRun says so, paused is paused, kernelDown does not answer', async () => {
    expect((await mk('firstRun').client.call('GET /setup')).first_run).toBe(true);
    expect((await mk('paused').client.call('GET /status')).paused).toBe(true);
    const err = await mk('kernelDown').client.call('GET /status').catch((e: unknown) => e);
    expect((err as ApiRequestError).code).toBe('kernel_unreachable');
  });

  it.each(ERROR_CODES)('error:%s answers every request with that code', async (code) => {
    const { client } = mk(`error:${code}`);
    const err = await client.call('GET /projects').catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiRequestError);
    expect((err as ApiRequestError).code).toBe(code);
  });

  it('can be reset to another scenario', async () => {
    const { client, kernel } = mk();
    kernel.setScenario('empty');
    expect((await client.call('GET /projects')).items).toEqual([]);
  });
});

describe('the AI connection refuses what the kernel refuses', () => {
  type Body = Record<string, unknown>;
  async function setup(client: ApiClient, body: Body): Promise<string> {
    try {
      await client.call('POST /setup/{step}', { params: { step: 'runtime' }, body: { step: 'runtime', ...body } as never });
      return 'ok';
    } catch (e) {
      return `${(e as ApiRequestError).status} ${(e as ApiRequestError).code}`;
    }
  }
  const signIn = { action: 'sign_in', option: 'claude-code.subscription', accept_terms: true };
  const addKey = (option: string, key: string): Body => ({ action: 'add_account', option, fields: { api_key: key }, accept_terms: true });

  it('takes no empty key, and no key for a way that signs in', async () => {
    const { client, kernel } = mk('firstRun');
    expect(await setup(client, addKey('claude-code.api_key', '  '))).toBe('422 validation_failed');
    expect(await setup(client, addKey('claude-code.subscription', 'a-made-up-key'))).toBe('400 bad_request');
    expect(kernel.state.setup.accounts).toEqual([]);
  });

  it('says what the kernel says of a provider that gives no usable answer', async () => {
    const { client } = mk('firstRun');
    const kernelSays =
      'The provider did not give a usable answer, so the key could not be tried. Check the internet connection and try again in a little while. Nothing was stored.';
    const added = client.call('POST /setup/{step}', { params: { step: 'runtime' }, body: { step: 'runtime', ...addKey('claude-code.api_key', 'offline-key') } as never });
    await expect(added).rejects.toThrow(kernelSays);
    const stored = mk().client.call('PUT /secrets/{name}', { params: { name: 'forge.github.token' }, body: 'offline-key' });
    await expect(stored).rejects.toThrow(kernelSays);
  });

  it('signs in only with a way that does, once the program is here, one at a time', async () => {
    const { client, kernel } = mk('firstRun');
    expect(await setup(client, { ...signIn, option: 'claude-code.api_key' })).toBe('400 bad_request');
    expect(await setup(client, signIn)).toBe('409 conflict');
    await setup(client, { ...signIn, action: 'install_program' });
    await client.call('GET /setup');
    await client.call('GET /setup');
    expect(await setup(client, { ...signIn, account: 'nobody' })).toBe('404 not_found');
    expect(await setup(client, signIn)).toBe('ok');
    expect(await setup(client, signIn)).toBe('409 conflict');
    // The account is there from the start, and says it is not signed in.
    expect(kernel.state.setup.accounts.map((a) => [a.id, a.standing.state])).toEqual([['main', 'refused']]);
  });

  it('takes a code only while one is waited for, and a cancel does not undo a sign-in that is done', async () => {
    const { client, kernel } = mk();
    const state = (): string | undefined => kernel.state.setup.sign_ins[0]?.state;
    expect(await setup(client, signIn)).toBe('ok');
    const account = kernel.state.setup.sign_ins[0]?.account ?? '';
    await client.call('GET /setup');
    expect(await setup(client, { action: 'sign_in_code', account, code: ' ' })).toBe('409 conflict');
    expect(await setup(client, { action: 'sign_in_code', account, code: 'abc' })).toBe('ok');
    await client.call('GET /setup');
    expect(state()).toBe('done');
    expect(kernel.state.setup.accounts.find((a) => a.id === account)?.standing.state).toBe('ok');
    expect(await setup(client, { action: 'sign_in_code', account, code: 'abc' })).toBe('409 conflict');
    expect(await setup(client, { action: 'cancel_sign_in', account })).toBe('ok');
    expect(state()).toBe('done');
    expect(await setup(client, { action: 'sign_in_code', account: 'nobody', code: 'abc' })).toBe('404 not_found');
  });

  it('knows no account it was never given', async () => {
    const { client } = mk();
    expect(await setup(client, { action: 'probe', account: 'nobody' })).toBe('404 not_found');
    expect(await setup(client, { action: 'map_effort', account: 'nobody', mapping: { small: 'm' } })).toBe('404 not_found');
  });

  it('does not take a setup file under another key', async () => {
    const { client } = mk();
    const saved = await client.call('GET /projects/{id}/manifest', { params: { id: 'my-site' } });
    const text = saved.text.replace('key = "SITE"', 'key = "OTHER"');
    const err = await client.call('POST /projects/{id}/manifest', { params: { id: 'my-site' }, body: { text, version: saved.version } }).catch((e: unknown) => e);
    expect((err as ApiRequestError).code).toBe('validation_failed');
  });
});
