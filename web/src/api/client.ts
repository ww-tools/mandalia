/** The engine refused, in words that can be shown. */
export class Refusal extends Error {
  readonly status: number;
  readonly code: string;
  readonly fix: string;
  constructor(status: number, code: string, message: string, fix: string) {
    super(fix === "" ? message : `${message} ${fix}`);
    this.status = status;
    this.code = code;
    this.fix = fix;
  }
}

/** Nothing answered at all. */
export class Unreachable extends Error {
  constructor(message = "mandalia is not answering.") {
    super(message);
  }
}

export const API = "/api/v1";

type Method = "GET" | "POST" | "PATCH" | "DELETE";

function field(value: unknown, name: string): string {
  if (typeof value !== "object" || value === null) return "";
  const found: unknown = Reflect.get(value, name);
  return typeof found === "string" ? found : "";
}

async function request(method: Method, path: string, body?: unknown): Promise<Response> {
  const headers = new Headers();
  if (method !== "GET") headers.set("Idempotency-Key", crypto.randomUUID());
  let payload: BodyInit | null = null;
  if (body instanceof FormData) payload = body;
  else if (body !== undefined) {
    headers.set("Content-Type", "application/json");
    payload = JSON.stringify(body);
  }
  let response: Response;
  try {
    response = await fetch(API + path, { method, headers, body: payload });
  } catch {
    throw new Unreachable();
  }
  if (response.ok) return response;
  const problem: unknown = await response.json().catch(() => null);
  if (problem === null && response.status >= 502) throw new Unreachable();
  const message = field(problem, "message") || "That did not work.";
  throw new Refusal(response.status, field(problem, "code"), message, field(problem, "fix"));
}

/** `T` is what docs/api.md promises for this call. */
export async function call<T>(method: Method, path: string, body?: unknown): Promise<T> {
  const response = await request(method, path, body);
  return (await response.json()) as T;
}

export async function text(path: string): Promise<string> {
  return (await request("GET", path)).text();
}
