// How a mock handler is written. A handler answers one endpoint of `Endpoints` (api/types.ts) with the typed
// response, or with `fail(...)`. It receives the request and the mock kernel (whose `state` it may change).
import type { Endpoints, EndpointKey, ApiErrorBody, Problem } from '../../types.ts';
import type { MockKernel } from '../kernel.ts';

export type BodyOf<K extends EndpointKey> = Endpoints[K] extends { body: infer B } ? B : undefined;

export interface MockRequest<K extends EndpointKey = EndpointKey> {
  method: string;
  /** The path after `/api/v1`. */
  path: string;
  /** Values of `{name}` in the endpoint's path. */
  params: Record<string, string>;
  query: URLSearchParams;
  headers: Headers;
  /** The parsed body; for `PUT /secrets/{name}` the raw text. */
  body: BodyOf<K>;
}

/** An error answer. */
export class Fail {
  readonly status: number;
  readonly body: ApiErrorBody & { problems?: Problem[] };
  constructor(status: number, code: string, message: string, problems?: Problem[]) {
    this.status = status;
    this.body = problems === undefined ? { code, message } : { code, message, problems };
  }
}

export function fail(status: number, code: string, message: string, problems?: Problem[]): Fail {
  return new Fail(status, code, message, problems);
}

export type Outcome<K extends EndpointKey> = Endpoints[K]['res'] | Fail;

export interface Route {
  key: EndpointKey;
  handle: (req: MockRequest, kernel: MockKernel) => unknown;
}

/** Types the handler's request and answer from the endpoint's entry in `Endpoints`. */
export function route<K extends EndpointKey>(
  key: K,
  handle: (req: MockRequest<K>, kernel: MockKernel) => Outcome<K> | Promise<Outcome<K>>,
): Route {
  return { key, handle: handle };
}

export type HandlerGroup = readonly Route[];

/** `?after=<cursor>&limit=<n>`: a cursor is the index of the next item. */
export function paginate<T>(items: readonly T[], query: URLSearchParams): { items: T[]; next: string | null } {
  const after = Number(query.get('after') ?? '0') || 0;
  const limit = Math.max(1, Math.min(500, Number(query.get('limit') ?? '100') || 100));
  const slice = items.slice(after, after + limit);
  const end = after + slice.length;
  return { items: slice, next: end < items.length ? String(end) : null };
}
