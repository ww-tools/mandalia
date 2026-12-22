// A small typed fetch client. Cookie session; `X-Window: 1` and an `Idempotency-Key` on state-changing
// calls; the event stream with resume. Every view reaches the kernel through this and nothing else.
import { ApiRequestError } from './errors.ts';
import type { ApiErrorBody, Endpoints, EndpointKey, Problem, StreamMessage, AuditEvent, TickEvent } from './types.ts';

export const API_PREFIX = '/api/v1';

type BodyOf<K extends EndpointKey> = Endpoints[K] extends { body: infer B } ? B : never;
type ResOf<K extends EndpointKey> = Endpoints[K]['res'];

type Query = Record<string, string | number | boolean | undefined>;

type CallOptions<K extends EndpointKey> = {
  /** Values for `{name}` in the path. */
  params?: Record<string, string | number>;
  query?: Query;
  signal?: AbortSignal;
  /** Reuse a key to make a repeat a no-op; one is made when absent. */
  idempotencyKey?: string;
} & ([BodyOf<K>] extends [never] ? { body?: undefined } : { body: BodyOf<K> });

interface ClientOptions {
  /** Defaults to the page's own origin (an empty string). */
  baseUrl?: string;
  /** Defaults to the global `fetch` at call time, so a test or the mock can replace it. */
  fetch?: typeof fetch;
  newKey?: () => string;
}

export type StreamState = { state: 'connecting' } | { state: 'open' } | { state: 'dropped'; since: string; attempt: number };

interface StreamOptions {
  /** The last sequence number already seen; the stream resumes after it. */
  after?: number;
  onMessage: (m: StreamMessage) => void;
  onState: (s: StreamState) => void;
  /** Delay before reconnect attempt n (1-based), in ms. Defaults to 1, 2, 4, 8, 10 seconds. */
  backoff?: (attempt: number) => number;
  /** Replace `setTimeout`, for tests. */
  schedule?: (fn: () => void, ms: number) => unknown;
  clear?: (handle: unknown) => void;
  now?: () => Date;
}

interface StreamHandle {
  close: () => void;
}

let keyCounter = 0;
function defaultKey(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') return crypto.randomUUID();
  keyCounter += 1;
  return `k-${Date.now().toString(36)}-${keyCounter}`;
}

/** `GET /projects/{id}` -> ['GET', '/projects/{id}']. */
export function splitKey(key: EndpointKey): [string, string] {
  const i = key.indexOf(' ');
  return [key.slice(0, i), key.slice(i + 1)];
}

export function fillPath(template: string, params: Record<string, string | number> | undefined): string {
  return template.replace(/\{([a-z_]+)\}/g, (_w, name: string) => {
    const v = params?.[name];
    if (v === undefined) throw new Error(`missing path parameter ${name} for ${template}`);
    return encodeURIComponent(String(v));
  });
}

function queryString(q: Query | undefined): string {
  if (q === undefined) return '';
  const parts: string[] = [];
  for (const [k, v] of Object.entries(q)) {
    if (v !== undefined) parts.push(`${encodeURIComponent(k)}=${encodeURIComponent(String(v))}`);
  }
  return parts.length === 0 ? '' : `?${parts.join('&')}`;
}

const STATE_CHANGING = new Set(['POST', 'PUT', 'PATCH', 'DELETE']);

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === 'object' && v !== null && !Array.isArray(v);
}

function errorFromStatus(status: number): ApiErrorBody {
  switch (status) {
    case 401:
      return { code: 'not_signed_in', message: 'Open mandalia from its icon.' };
    case 403:
      return { code: 'forbidden', message: 'Not allowed.' };
    case 404:
      return { code: 'not_found', message: 'Not found.' };
    case 409:
      return { code: 'conflict', message: 'Something changed.' };
    case 422:
      return { code: 'validation_failed', message: 'Some values are not valid.' };
    case 400:
      return { code: 'bad_request', message: 'The request could not be read.' };
    case 502:
    case 503:
      return { code: 'kernel_not_ready', message: 'Still starting.' };
    default:
      return { code: status >= 500 ? 'server_error' : 'unknown_error', message: `Unexpected answer ${status}.` };
  }
}

async function readError(res: Response): Promise<ApiRequestError> {
  let body: ApiErrorBody | null = null;
  let problems: Problem[] = [];
  try {
    const parsed: unknown = await res.json();
    if (isRecord(parsed) && typeof parsed['code'] === 'string' && typeof parsed['message'] === 'string') {
      body = { code: parsed['code'], message: parsed['message'] };
      const p = parsed['problems'];
      if (Array.isArray(p)) {
        problems = p.filter((x): x is Problem => isRecord(x) && typeof x['key'] === 'string' && typeof x['message'] === 'string');
      }
    }
  } catch {
    body = null;
  }
  return new ApiRequestError(res.status, body ?? errorFromStatus(res.status), problems);
}

export class ApiClient {
  private readonly baseUrl: string;
  private readonly fetchImpl: typeof fetch | undefined;
  private readonly newKey: () => string;

  constructor(options: ClientOptions = {}) {
    this.baseUrl = options.baseUrl ?? '';
    this.fetchImpl = options.fetch;
    this.newKey = options.newKey ?? defaultKey;
  }

  private doFetch(input: string, init: RequestInit): Promise<Response> {
    const f = this.fetchImpl ?? globalThis.fetch.bind(globalThis);
    return f(input, init);
  }

  /** One call. Throws ApiRequestError; a network failure is `kernel_unreachable`. */
  async call<K extends EndpointKey>(key: K, options?: CallOptions<K>): Promise<ResOf<K>> {
    const [method, template] = splitKey(key);
    const o = (options ?? {}) as { params?: Record<string, string | number>; query?: Query; signal?: AbortSignal; idempotencyKey?: string; body?: unknown };
    const url = `${this.baseUrl}${API_PREFIX}${fillPath(template, o.params)}${queryString(o.query)}`;
    const headers: Record<string, string> = { Accept: 'application/json' };
    const init: RequestInit = { method, headers, credentials: 'same-origin' };
    if (o.signal !== undefined) init.signal = o.signal;
    if (STATE_CHANGING.has(method)) {
      headers['X-Window'] = '1';
      headers['Idempotency-Key'] = o.idempotencyKey ?? this.newKey();
    }
    if (o.body !== undefined) {
      if (typeof o.body === 'string') {
        headers['Content-Type'] = 'text/plain; charset=utf-8';
        init.body = o.body;
      } else {
        headers['Content-Type'] = 'application/json';
        init.body = JSON.stringify(o.body);
      }
    }
    let res: Response;
    try {
      res = await this.doFetch(url, init);
    } catch (e) {
      if (e instanceof DOMException && e.name === 'AbortError') throw e;
      throw new ApiRequestError(0, { code: 'kernel_unreachable', message: 'The kernel did not answer.' });
    }
    if (!res.ok) throw await readError(res);
    if (res.status === 204) return undefined as unknown as ResOf<K>;
    return (await res.json()) as ResOf<K>;
  }

  /** The stylesheet of a theme pack, as text. */
  async themeCss(id: string, signal?: AbortSignal): Promise<string> {
    const init: RequestInit = { credentials: 'same-origin' };
    if (signal !== undefined) init.signal = signal;
    const res = await this.doFetch(`${this.baseUrl}/theme/${encodeURIComponent(id)}.css`, init);
    if (!res.ok) throw await readError(res);
    return res.text();
  }

  /** A kept file of a run, by its hash, as text. */
  async blobText(hash: string, signal?: AbortSignal): Promise<string> {
    const init: RequestInit = { credentials: 'same-origin' };
    if (signal !== undefined) init.signal = signal;
    let res: Response;
    try {
      res = await this.doFetch(`${this.baseUrl}${API_PREFIX}/blobs/${encodeURIComponent(hash)}`, init);
    } catch (e) {
      if (e instanceof DOMException && e.name === 'AbortError') throw e;
      throw new ApiRequestError(0, { code: 'kernel_unreachable', message: 'The kernel did not answer.' });
    }
    if (!res.ok) throw await readError(res);
    return res.text();
  }

  /**
   * The event stream, with resume: after a drop it reconnects with `Last-Event-ID` set to the last
   * sequence number seen, so no event is missed or repeated. `onState` reports connecting, open and dropped.
   */
  stream(options: StreamOptions): StreamHandle {
    const schedule = options.schedule ?? ((fn, ms) => setTimeout(fn, ms));
    const clear = options.clear ?? ((h) => {
      clearTimeout(h as ReturnType<typeof setTimeout>);
    });
    const backoff = options.backoff ?? ((n) => Math.min(10000, 1000 * 2 ** (n - 1)));
    const now = options.now ?? (() => new Date());
    let lastId = options.after;
    let closed = false;
    let attempt = 0;
    let timer: unknown = null;
    let abort: AbortController | null = null;
    let droppedSince: string | null = null;

    const drop = (): void => {
      if (closed) return;
      attempt += 1;
      droppedSince ??= now().toISOString();
      options.onState({ state: 'dropped', since: droppedSince, attempt });
      timer = schedule(() => {
        void connect();
      }, backoff(attempt));
    };

    const connect = async (): Promise<void> => {
      if (closed) return;
      abort = new AbortController();
      if (attempt === 0) options.onState({ state: 'connecting' });
      const headers: Record<string, string> = { Accept: 'text/event-stream' };
      if (lastId !== undefined) headers['Last-Event-ID'] = String(lastId);
      try {
        const res = await this.doFetch(`${this.baseUrl}${API_PREFIX}/stream`, {
          method: 'GET',
          headers,
          credentials: 'same-origin',
          signal: abort.signal,
        });
        if (!res.ok || res.body === null) {
          drop();
          return;
        }
        attempt = 0;
        droppedSince = null;
        options.onState({ state: 'open' });
        const reader = res.body.getReader();
        const decoder = new TextDecoder();
        let buffer = '';
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          buffer += decoder.decode(value, { stream: true });
          let cut = buffer.indexOf('\n\n');
          while (cut >= 0) {
            const frame = buffer.slice(0, cut);
            buffer = buffer.slice(cut + 2);
            const message = parseFrame(frame);
            if (message !== null) {
              if (message.type === 'audit') lastId = message.seq;
              options.onMessage(message);
            }
            cut = buffer.indexOf('\n\n');
          }
        }
        drop();
      } catch {
        // eslint-disable-next-line @typescript-eslint/no-unnecessary-condition -- `closed` is set by close()
        if (!closed) drop();
      }
    };

    void connect();
    return {
      close: () => {
        closed = true;
        if (timer !== null) clear(timer);
         
        abort?.abort();
      },
    };
  }
}

/** Parses one server-sent-events frame. Comments and unknown shapes give null. */
export function parseFrame(frame: string): StreamMessage | null {
  let event = 'message';
  let id: string | undefined;
  const data: string[] = [];
  for (const line of frame.split('\n')) {
    if (line.startsWith(':')) continue;
    const colon = line.indexOf(':');
    const field = colon < 0 ? line : line.slice(0, colon);
    const value = colon < 0 ? '' : line.slice(colon + 1).replace(/^ /, '');
    if (field === 'event') event = value;
    else if (field === 'id') id = value;
    else if (field === 'data') data.push(value);
  }
  if (data.length === 0) return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(data.join('\n'));
  } catch {
    return null;
  }
  if (!isRecord(parsed)) return null;
  const seq = typeof parsed['seq'] === 'number' ? parsed['seq'] : Number(id ?? 0);
  const at = typeof parsed['at'] === 'string' ? parsed['at'] : '';
  if (event === 'tick') {
    const tick: TickEvent = { type: 'tick', seq, at };
    return tick;
  }
  if (typeof parsed['kind'] !== 'string' || typeof parsed['stream'] !== 'string' || typeof parsed['summary'] !== 'string') return null;
  const audit: AuditEvent = { type: 'audit', seq, kind: parsed['kind'], stream: parsed['stream'], at, summary: parsed['summary'] };
  return audit;
}
