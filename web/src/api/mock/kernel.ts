// The mock kernel: an in-memory implementation of every endpoint in api/types.ts. It exposes a `fetch`, so it
// installs into a test's `fetch`, into `vite dev`, or behind scripts/serve-mock.mjs. Deterministic: a fixed
// clock and counted ids. Handlers live in ./handlers; the list of them is ./handlers/registry.ts.
import type { StreamMessage } from '../types.ts';
import { API_PREFIX, splitKey } from '../client.ts';
import { Fail } from './handlers/types.ts';
import type { HandlerGroup, MockRequest, Route } from './handlers/types.ts';
import { handlerGroups } from './handlers/registry.ts';
import { applyScenario } from './scenarios.ts';
import type { ScenarioName } from './scenarios.ts';
import { createState } from './seed.ts';
import type { MockState } from './state.ts';

export interface MockKernelOptions {
  scenario?: ScenarioName;
  /** Replace the handler list, to test one group alone. */
  groups?: readonly HandlerGroup[];
}

interface Failure {
  method: string | null;
  path: RegExp;
  status: number;
  code: string;
  message: string;
  /** How many more requests fail; Infinity for always. */
  times: number;
}

interface RecordedCall {
  method: string;
  path: string;
  body: unknown;
  headers: Record<string, string>;
}

interface CompiledRoute {
  method: string;
  re: RegExp;
  names: string[];
  route: Route;
}

function compile(route: Route): CompiledRoute {
  const [method, template] = splitKey(route.key);
  const names: string[] = [];
  const pattern = template.replace(/\{([a-z_]+)\}/g, (_w, n: string) => {
    names.push(n);
    return '([^/]+)';
  });
  return { method, re: new RegExp(`^${pattern}$`), names, route };
}

const enc = new TextEncoder();

export class MockKernel {
  state: MockState;
  scenario: ScenarioName;
  /** When true every request fails like a kernel that is not running. */
  down = false;
  /** Every call the interface made, oldest first. Tests read it. */
  readonly calls: RecordedCall[] = [];
  private readonly routes: CompiledRoute[];
  private failures: Failure[] = [];
  private readonly streams = new Set<ReadableStreamDefaultController<Uint8Array>>();

  constructor(options: MockKernelOptions = {}) {
    this.state = createState();
    this.scenario = options.scenario ?? 'default';
    this.routes = (options.groups ?? handlerGroups).flatMap((g) => g.map(compile));
    applyScenario(this, this.scenario);
  }

  /** Start over with a scenario. Open streams are closed, as a restart would. */
  setScenario(name: ScenarioName): void {
    this.dropStream();
    this.state = createState();
    this.failures = [];
    this.down = false;
    this.calls.length = 0;
    this.scenario = name;
    applyScenario(this, name);
  }

  failEvery(path: RegExp, status: number, code: string, message: string): void {
    this.failures.push({ method: null, path, status, code, message, times: Infinity });
  }

  /** Make the next `times` requests that match fail with an error. */
  failNext(method: string | null, path: RegExp | string, code: string, status: number, message = 'The mock kernel was told to fail.', times = 1): void {
    const re = typeof path === 'string' ? new RegExp(`^${path.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`) : path;
    this.failures.push({ method, path: re, status, code, message, times });
  }

  clearFailures(): void {
    this.failures = [];
  }

  // ---------------------------------------------------------------- events

  /** Records an audit event and sends it to every open stream. */
  audit(kind: string, stream: string, summary: string): void {
    this.state.seq += 1;
    const m: StreamMessage = { type: 'audit', seq: this.state.seq, kind, stream, at: this.state.now.toISOString(), summary };
    this.state.events.push(m);
    this.send(m);
  }

  tick(): void {
    this.state.seq += 1;
    this.send({ type: 'tick', seq: this.state.seq, at: this.state.now.toISOString() });
  }

  advance(ms: number): void {
    this.state.now = new Date(this.state.now.getTime() + ms);
  }

  /** Close every open stream from the kernel's side, as a dropped connection does. */
  dropStream(): void {
    for (const c of this.streams) {
      try {
        c.close();
      } catch {
        // already closed
      }
    }
    this.streams.clear();
  }

  private send(m: StreamMessage): void {
    const frame =
      m.type === 'tick'
        ? `event: tick\nid: ${m.seq}\ndata: ${JSON.stringify({ seq: m.seq, at: m.at })}\n\n`
        : `id: ${m.seq}\ndata: ${JSON.stringify({ seq: m.seq, kind: m.kind, stream: m.stream, at: m.at, summary: m.summary })}\n\n`;
    for (const c of this.streams) {
      try {
        c.enqueue(enc.encode(frame));
      } catch {
        this.streams.delete(c);
      }
    }
  }

  private openStream(lastId: number | null): Response {
    let ctl: ReadableStreamDefaultController<Uint8Array> | null = null;
    const body = new ReadableStream<Uint8Array>({
      start: (controller) => {
        ctl = controller;
        controller.enqueue(enc.encode(': open\n\n'));
        for (const e of this.state.events) {
          if (lastId !== null && e.seq > lastId) {
            controller.enqueue(enc.encode(`id: ${e.seq}\ndata: ${JSON.stringify({ seq: e.seq, kind: e.kind, stream: e.stream, at: e.at, summary: e.summary })}\n\n`));
          }
        }
        this.streams.add(controller);
      },
      cancel: () => {
        if (ctl !== null) this.streams.delete(ctl);
      },
    });
    return new Response(body, { status: 200, headers: { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store' } });
  }

  // ---------------------------------------------------------------- fetch

  /** Same shape as `fetch`; install it where the client looks, with `installMock` (./install.ts). */
  readonly fetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    if (this.down) throw new TypeError('Failed to fetch');
    const url = new URL(typeof input === 'string' ? input : input instanceof URL ? input.href : input.url, 'http://mock.local');
    const method = (init?.method ?? (input instanceof Request ? input.method : 'GET')).toUpperCase();
    const headers = new Headers(init?.headers ?? (input instanceof Request ? input.headers : undefined));
    if (init?.signal?.aborted === true) throw new DOMException('Aborted', 'AbortError');

    if (url.pathname.startsWith('/theme/')) return this.json(404, { code: 'not_found', message: 'The mock kernel serves no theme files.' });
    if (!url.pathname.startsWith(API_PREFIX)) return this.json(404, { code: 'not_found', message: 'Not an API path.' });
    const path = url.pathname.slice(API_PREFIX.length) || '/';

    const rawBody = typeof init?.body === 'string' ? init.body : undefined;
    const record: RecordedCall = { method, path, body: undefined, headers: Object.fromEntries(headers.entries()) };
    this.calls.push(record);

    if (method === 'GET' && path === '/stream') {
      const f = this.matchFailure(method, path);
      if (f !== null) return this.json(f.status, { code: f.code, message: f.message });
      const last = headers.get('Last-Event-ID');
      return this.openStream(last === null ? null : Number(last));
    }

    const failure = this.matchFailure(method, path);
    if (failure !== null) return this.json(failure.status, { code: failure.code, message: failure.message });

    if (method !== 'GET' && headers.get('X-Window') !== '1') {
      return this.json(403, { code: 'forbidden', message: 'A change must carry the X-Window header.' });
    }

    // A kept file is bytes, not JSON, so it has no row in the typed routes.
    if (method === 'GET' && path.startsWith('/blobs/')) return new Response(`The contents of ${decodeURIComponent(path.slice(7))}.\nAll tests passed.\n`, { status: 200, headers: { 'Content-Type': 'application/octet-stream' } });

    let hit: { r: CompiledRoute; params: Record<string, string> } | null = null;
    let pathMatched = false;
    for (const r of this.routes) {
      const m = r.re.exec(path);
      if (m === null) continue;
      pathMatched = true;
      if (r.method !== method) continue;
      const params: Record<string, string> = {};
      r.names.forEach((n, i) => {
        params[n] = decodeURIComponent(m[i + 1] ?? '');
      });
      hit = { r, params };
      break;
    }
    if (hit === null) {
      return pathMatched ? this.json(405, { code: 'bad_request', message: 'That method is not allowed here.' }) : this.json(404, { code: 'not_found', message: 'There is no such endpoint.' });
    }

    let body: unknown = undefined;
    if (rawBody !== undefined && rawBody !== '') {
      const isText = headers.get('Content-Type')?.startsWith('text/plain') === true;
      if (isText) body = rawBody;
      else {
        try {
          body = JSON.parse(rawBody);
        } catch {
          return this.json(400, { code: 'bad_request', message: 'The body is not JSON.' });
        }
      }
    }
    record.body = body;
    const req: MockRequest = { method, path, params: hit.params, query: url.searchParams, headers, body: body as MockRequest['body'] };
    const out = await hit.r.route.handle(req, this);
    if (out instanceof Fail) return this.json(out.status, out.body);
    if (out === undefined) return new Response(null, { status: 204 });
    return this.json(200, out);
  };

  private matchFailure(method: string, path: string): Failure | null {
    for (const f of this.failures) {
      if (f.times <= 0) continue;
      if (f.method !== null && f.method !== method) continue;
      if (!f.path.test(path)) continue;
      f.times -= 1;
      return f;
    }
    return null;
  }

  private json(status: number, body: unknown): Response {
    return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
  }

}

export function createMockKernel(options: MockKernelOptions = {}): MockKernel {
  return new MockKernel(options);
}
