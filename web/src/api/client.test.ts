// enforces: A5 (cookie session, X-Window, idempotency keys), spec 03 section 10 (stream resume, "unreachable since")
import { describe, expect, it, vi } from 'vitest';
import { ApiClient, fillPath, parseFrame, splitKey } from './client.ts';
import { ApiRequestError } from './errors.ts';
import { createMockKernel } from './mock/kernel.ts';
import type { StreamMessage } from './types.ts';
import type { StreamState } from './client.ts';

function setup(scenario?: Parameters<typeof createMockKernel>[0]) {
  const kernel = createMockKernel(scenario);
  let n = 0;
  const client = new ApiClient({ fetch: kernel.fetch, newKey: () => `k${++n}` });
  return { kernel, client };
}

describe('paths', () => {
  it('splits an endpoint key and fills its parameters', () => {
    expect(splitKey('GET /projects/{id}')).toEqual(['GET', '/projects/{id}']);
    expect(fillPath('/projects/{id}/onboard', { id: 'my site' })).toBe('/projects/my%20site/onboard');
    expect(() => fillPath('/projects/{id}', {})).toThrow(/missing path parameter id/);
  });
});

describe('calls', () => {
  it('sends the window header and an idempotency key on a change, and neither on a read', async () => {
    const { kernel, client } = setup();
    await client.call('GET /status');
    await client.call('POST /pause');
    const [read, change] = kernel.calls;
    expect(read?.headers['x-window']).toBeUndefined();
    expect(read?.headers['idempotency-key']).toBeUndefined();
    expect(change?.headers['x-window']).toBe('1');
    expect(change?.headers['idempotency-key']).toBe('k1');
  });

  it('lets a caller reuse one idempotency key for a retry', async () => {
    const { kernel, client } = setup();
    await client.call('POST /pause', { idempotencyKey: 'same' });
    await client.call('POST /pause', { idempotencyKey: 'same' });
    expect(kernel.calls.map((c) => c.headers['idempotency-key'])).toEqual(['same', 'same']);
  });

  it('sends JSON bodies as JSON and a secret as plain text', async () => {
    const { kernel, client } = setup();
    await client.call('POST /drafts', { body: { project: 'my-site', text: 'Add a search box to the blog' } });
    await client.call('PUT /secrets/{name}', { params: { name: 'runtime.main.api_key' }, body: 'sk-test-value' });
    expect(kernel.calls[0]?.headers['content-type']).toBe('application/json');
    expect(kernel.calls[1]?.headers['content-type']).toMatch(/^text\/plain/);
    expect(kernel.calls[1]?.body).toBe('sk-test-value');
  });

  it('turns an error answer into an ApiRequestError with its code and problems', async () => {
    const { client } = setup();
    const err = await client.call('PATCH /config', { body: { version: 7, changes: { 'limits.max_parallel': 99 } } }).catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiRequestError);
    const e = err as ApiRequestError;
    expect(e.code).toBe('validation_failed');
    expect(e.status).toBe(422);
    expect(e.problems[0]?.key).toBe('limits.max_parallel');
  });

  it('reports a kernel that does not answer as kernel_unreachable', async () => {
    const { kernel, client } = setup();
    kernel.down = true;
    const err = await client.call('GET /status').catch((e: unknown) => e);
    expect((err as ApiRequestError).code).toBe('kernel_unreachable');
  });

  it('rejects a change that lacks the window header (the mock enforces what the kernel does)', async () => {
    const { kernel } = setup();
    const res = await kernel.fetch('/api/v1/pause', { method: 'POST' });
    expect(res.status).toBe(403);
  });
});

describe('event frames', () => {
  it('parses an audit frame, a tick frame, and ignores comments and junk', () => {
    expect(parseFrame('id: 4\ndata: {"seq":4,"kind":"ticket.created","stream":"SITE-1","at":"2026-12-21T15:04:00.000Z","summary":"x"}')).toEqual({
      type: 'audit',
      seq: 4,
      kind: 'ticket.created',
      stream: 'SITE-1',
      at: '2026-12-21T15:04:00.000Z',
      summary: 'x',
    });
    expect(parseFrame('event: tick\ndata: {"seq":5,"at":"t"}')).toEqual({ type: 'tick', seq: 5, at: 't' });
    expect(parseFrame(': open')).toBeNull();
    expect(parseFrame('data: not json')).toBeNull();
  });
});

describe('the event stream', () => {
  it('delivers events, drops, reconnects with the last id, and misses and repeats nothing', async () => {
    const { kernel, client } = setup();
    const seen: StreamMessage[] = [];
    const states: StreamState[] = [];
    const handle = client.stream({ onMessage: (m) => seen.push(m), onState: (s) => states.push(s), backoff: () => 5 });
    await vi.waitFor(() => expect(states.map((s) => s.state)).toContain('open'));

    kernel.audit('ticket.created', 'SITE-40', 'One');
    await vi.waitFor(() => expect(seen).toHaveLength(1));

    kernel.dropStream();
    kernel.audit('ticket.created', 'SITE-41', 'Two, sent while the stream was down');
    await vi.waitFor(() => expect(states.map((s) => s.state)).toContain('dropped'));
    await vi.waitFor(() => expect(seen).toHaveLength(2));

    kernel.audit('ticket.created', 'SITE-42', 'Three');
    await vi.waitFor(() => expect(seen).toHaveLength(3));
    expect(seen.map((m) => (m.type === 'audit' ? m.summary : ''))).toEqual(['One', 'Two, sent while the stream was down', 'Three']);
    expect(kernel.calls.filter((c) => c.path === '/stream').at(-1)?.headers['last-event-id']).toBe(String(seen[0]?.seq));

    const dropped = states.find((s) => s.state === 'dropped');
    expect(dropped?.state === 'dropped' ? dropped.since : '').toMatch(/^\d{4}-\d\d-\d\dT/);
    handle.close();
  });

  it('keeps trying while the kernel is down, and says since when', async () => {
    const { kernel, client } = setup();
    const states: StreamState[] = [];
    kernel.down = true;
    const handle = client.stream({ onMessage: () => undefined, onState: (s) => states.push(s), backoff: () => 5 });
    await vi.waitFor(() => expect(states.filter((s) => s.state === 'dropped').length).toBeGreaterThanOrEqual(2));
    const sinces = new Set(states.flatMap((s) => (s.state === 'dropped' ? [s.since] : [])));
    expect(sinces.size).toBe(1);
    kernel.down = false;
    await vi.waitFor(() => expect(states.at(-1)?.state).toBe('open'));
    handle.close();
  });
});
