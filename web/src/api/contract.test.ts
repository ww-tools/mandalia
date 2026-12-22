// The pages say what the kernel says (design 7, spec 11-app section 4). `api/types.ts` and the mock kernel are compared
// with the kernel's OpenAPI document: a route or field the pages use that the kernel does not have fails here, and so
// does an answer of the mock kernel that the real one could not give.
import { join } from 'node:path';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';
import { createMockKernel } from './mock/kernel.ts';
import type { MockKernel } from './mock/kernel.ts';
import { listFiles, readText, someOf } from '../../scripts/read.ts';

const SRC = join(import.meta.dirname, '..');
const PREFIX = '/api/v1';

/** The only routes the pages may use before the kernel has them, each with the milestone that brings it. */
const LATER: Record<string, string> = {
  'GET /code-host/repos': 'M7',
  'GET /themes': 'M9',
  'GET /modules': 'M9',
  'POST /modules/{id}/enable': 'M9',
  'POST /modules/{id}/disable': 'M9',
  'POST /upgrade/check': 'M10',
  'POST /upgrade/approve': 'M10',
  'POST /restart': 'M11',
};

/**
 * The same for fields of routes the kernel has: a project made from a starter or picked from the code host, and what
 * an upgrade says.
 */
const LATER_FIELDS: Record<string, string> = {
  '.source.repo': 'M7',
  '.source.starter': 'M9',
  '.banners[].version': 'M10',
  '.upgrade.version': 'M10',
  '.upgrade.notes': 'M10',
  '.upgrade.needs_approval': 'M10',
  '.upgrade.reason': 'M10',
};
const later = (problem: string): string | undefined => Object.keys(LATER_FIELDS).find((f) => problem.includes(`${f}: the kernel has no such field`));

interface Schema {
  $ref?: string;
  type?: string | string[];
  anyOf?: Schema[];
  oneOf?: Schema[];
  properties?: Record<string, Schema>;
  required?: string[];
  items?: Schema;
  additionalProperties?: boolean | Schema;
  enum?: unknown[];
}
interface Operation {
  parameters?: { in: string; name: string }[];
  requestBody?: { content: Record<string, { schema?: Schema }> };
  responses: Record<string, { content?: Record<string, { schema?: Schema }> }>;
}
const document_ = JSON.parse(readText(join(SRC, '..', '..', 'crates', 'api', 'golden', 'openapi.json'))) as {
  components: { schemas: Record<string, Schema> };
  paths: Record<string, Record<string, Operation>>;
};

const bare = (path: string): string => path.replace(/\{[a-z_]+\}/g, '{}');

const operations = new Map<string, Operation>();
for (const [path, methods] of Object.entries(document_.paths)) {
  for (const [method, op] of Object.entries(methods)) operations.set(`${method.toUpperCase()} ${bare(path.replace(PREFIX, ''))}`, op);
}
const operation = (key: string): Operation | undefined => operations.get(bare(key));

/** A schema with its reference followed and its alternatives apart. */
function alternatives(s: Schema): Schema[] {
  if (s.$ref !== undefined) return alternatives(document_.components.schemas[s.$ref.split('/').pop() ?? ''] ?? {});
  const any = s.anyOf ?? s.oneOf;
  if (any !== undefined) return any.flatMap(alternatives);
  if (Array.isArray(s.type)) return s.type.map((type) => ({ ...s, type }));
  return [s];
}
const isAny = (s: Schema): boolean => s.type === undefined && s.properties === undefined && s.additionalProperties === undefined && s.items === undefined;

function answerSchema(op: Operation): Schema | undefined {
  for (const [status, r] of Object.entries(op.responses)) {
    if (status.startsWith('2')) return r.content?.['application/json']?.schema;
  }
  return undefined;
}

function sources(dir: string): string[] {
  const code = listFiles(dir).filter((name) => /\.tsx?$/.test(name) && !/\.test\.tsx?$/.test(name));
  return someOf(code, 'source file', dir).map((name) => join(dir, name));
}

/** Every name given in an object literal, with those of the objects spread or chosen inside it. */
function givenNames(node: ts.Expression): string[] | null {
  if (ts.isParenthesizedExpression(node)) return givenNames(node.expression);
  if (ts.isConditionalExpression(node)) {
    const a = givenNames(node.whenTrue);
    const b = givenNames(node.whenFalse);
    return a === null || b === null ? null : [...a, ...b];
  }
  if (!ts.isObjectLiteralExpression(node)) return null;
  const out: string[] = [];
  for (const p of node.properties) {
    if (ts.isSpreadAssignment(p)) {
      const inner = givenNames(p.expression);
      if (inner === null) return null;
      out.push(...inner);
    } else out.push(p.name.getText());
  }
  return out;
}

/** Each `call('KEY', { query })` of a source file, however it is laid out. */
function queries(path: string): { key: string; names: string[] | null }[] {
  const found: { key: string; names: string[] | null }[] = [];
  const visit = (node: ts.Node): void => {
    if (ts.isCallExpression(node)) {
      const [first, options] = node.arguments;
      if (first !== undefined && ts.isStringLiteral(first) && options !== undefined && ts.isObjectLiteralExpression(options)) {
        for (const p of options.properties) {
          if (p.name?.getText() !== 'query') continue;
          found.push({ key: first.text, names: ts.isPropertyAssignment(p) ? givenNames(p.initializer) : null });
        }
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(ts.createSourceFile(path, readText(path), ts.ScriptTarget.ES2023, true));
  return found;
}

// ---------------------------------------------------------------- types.ts against the document

const file = join(SRC, 'api', 'types.ts');
const program = ts.createProgram([file], { strict: true, target: ts.ScriptTarget.ES2023, module: ts.ModuleKind.ESNext, noEmit: true, allowImportingTsExtensions: true, exactOptionalPropertyTypes: true });
const checker = program.getTypeChecker();
const source = program.getSourceFile(file);
if (source === undefined) throw new Error('types.ts was not read');

function endpoints(): { key: string; res: ts.Type; body: ts.Type | null }[] {
  const found = source?.statements.find((n): n is ts.InterfaceDeclaration => ts.isInterfaceDeclaration(n) && n.name.text === 'Endpoints');
  if (found === undefined) throw new Error('no Endpoints');
  return checker.getTypeAtLocation(found).getProperties().map((p) => {
    const row = checker.getTypeOfSymbol(p);
    const part = (name: string): ts.Type | null => {
      const s = row.getProperty(name);
      return s === undefined ? null : checker.getTypeOfSymbol(s);
    };
    const res = part('res');
    if (res === null) throw new Error(`${p.name} has no answer`);
    return { key: p.name, res, body: part('body') };
  });
}

const parts = (t: ts.Type): ts.Type[] => (t.isUnion() ? t.types : [t]);
const has = (t: ts.Type, flags: ts.TypeFlags): boolean => (t.flags & flags) !== 0;

function kindOf(t: ts.Type): string {
  if (has(t, ts.TypeFlags.StringLike)) return 'string';
  if (has(t, ts.TypeFlags.NumberLike)) return 'number';
  if (has(t, ts.TypeFlags.BooleanLike)) return 'boolean';
  if (checker.isArrayType(t)) return 'array';
  if (has(t, ts.TypeFlags.Object | ts.TypeFlags.Intersection)) return 'object';
  return 'unknown';
}
const sameKind = (kind: string, s: Schema): boolean => isAny(s) || s.type === kind || (kind === 'number' && s.type === 'integer') || (kind === 'object' && s.type === undefined);

/**
 * Compares what the pages say (`types`, any of which may occur) with what the kernel says. In an answer the kernel may
 * say more than the pages read; in a body the pages may say less than the kernel takes, but never leave out a must.
 */
function compare(types: ts.Type[], schema: Schema, at: string, side: 'answer' | 'body', out: string[], seen: number, must = true): void {
  if (seen > 12) return;
  const kernel = alternatives(schema);
  const solid = kernel.filter((s) => s.type !== 'null');
  const all = types.flatMap(parts);
  const pageNull = all.some((t) => has(t, ts.TypeFlags.Null));
  const values = all.filter((t) => !has(t, ts.TypeFlags.Null | ts.TypeFlags.Undefined | ts.TypeFlags.Never));
  const kernelNull = solid.length < kernel.length || kernel.some(isAny);
  // The kernel writes `null` for what it does not have. A field of only some states is read in those states alone.
  if (side === 'answer' && must && solid.length < kernel.length && !pageNull) out.push(`${at}: the kernel may say null`);
  if (side === 'body' && pageNull && !kernelNull) out.push(`${at}: the kernel takes no null`);
  if (solid.length === 0 || solid.some(isAny)) return;

  for (const kind of new Set(values.map(kindOf))) {
    const fits = solid.filter((s) => sameKind(kind, s));
    if (fits.length === 0) {
      out.push(`${at}: the pages have ${kind}, the kernel has ${solid.map((s) => s.type ?? 'object').join(' or ')}`);
      continue;
    }
    const of = values.filter((t) => kindOf(t) === kind);
    const s = fits[0] ?? {};
    if (kind === 'array') {
      const items = of.map((t) => checker.getTypeArguments(t as ts.TypeReference)[0]).filter((t): t is ts.Type => t !== undefined);
      compare(items, s.items ?? {}, `${at}[]`, side, out, seen + 1);
    }
    if (kind === 'object') compareObject(of, s, at, side, out, seen);
  }
}

function compareObject(of: ts.Type[], s: Schema, at: string, side: 'answer' | 'body', out: string[], seen: number): void {
  const names = new Set(of.flatMap((t) => checker.getPropertiesOfType(t).map((p) => p.name)));
  const index = of.map((t) => checker.getIndexTypeOfType(t, ts.IndexKind.String)).filter((t): t is ts.Type => t !== undefined);
  const free = s.additionalProperties;
  if (index.length > 0 && typeof free === 'object') compare(index, free, `${at}{}`, side, out, seen + 1);
  for (const name of names) {
    const symbols = of.map((t) => checker.getPropertyOfType(t, name));
    const types = symbols.filter((p) => p !== undefined).map((p) => checker.getTypeOfSymbol(p));
    const field = s.properties?.[name] ?? (typeof free === 'object' ? free : free === true ? {} : undefined);
    if (field === undefined) {
      if (types.some((t) => !has(t, ts.TypeFlags.Never | ts.TypeFlags.Undefined))) out.push(`${at}.${name}: the kernel has no such field`);
      continue;
    }
    const always = symbols.every((p) => p !== undefined && (p.flags & ts.SymbolFlags.Optional) === 0);
    const canBeNull = alternatives(field).some((x) => x.type === 'null' || isAny(x));
    if (side === 'answer' && always && !canBeNull && s.properties?.[name] !== undefined && s.required?.includes(name) !== true) out.push(`${at}.${name}: the kernel may leave it out`);
    compare(types, field, `${at}.${name}`, side, out, seen + 1, always);
  }
  if (side !== 'body') return;
  for (const name of s.required ?? []) {
    if (!of.every((t) => checker.getPropertyOfType(t, name) !== undefined)) out.push(`${at}.${name}: the kernel needs it`);
  }
}

describe('the pages and the kernel', () => {
  it('every route the pages use is the kernel’s, or is named with its later milestone', () => {
    const missing = endpoints().map((e) => e.key).filter((k) => operation(k) === undefined);
    expect(missing.sort()).toEqual(Object.keys(LATER).sort());
  });

  it('every field the pages read or send is the kernel’s', () => {
    const out: string[] = [];
    for (const { key, res, body } of endpoints()) {
      const op = operation(key);
      if (op === undefined) continue;
      const answer = answerSchema(op);
      if (answer === undefined) out.push(`${key}: the kernel answers no JSON`);
      else compare([res], answer, `${key} ->`, 'answer', out, 0);
      const taken = op.requestBody?.content;
      if (body === null) {
        const needs = Object.values(taken ?? {}).flatMap((c) => alternatives(c.schema ?? {})).flatMap((x) => x.required ?? []);
        if (needs.length > 0) out.push(`${key}: the kernel needs a body with ${needs.join(', ')}`);
      } else if (taken === undefined) out.push(`${key}: the kernel takes no body`);
      else compare([body], Object.values(taken)[0]?.schema ?? {}, `${key} body`, 'body', out, 0);
    }
    expect(out.filter((problem) => later(problem) === undefined)).toEqual([]);
    // An exception that nothing needs any more is taken off the list.
    expect(new Set(out.map(later).filter((f) => f !== undefined))).toEqual(new Set(Object.keys(LATER_FIELDS)));
  });

  it('has every query name and every plain address the client uses', () => {
    const out: string[] = [];
    const asked = sources(SRC).flatMap(queries);
    // A search that finds nothing proves nothing.
    expect(asked.length).toBeGreaterThan(25);
    for (const { key, names } of asked) {
      if (operation(key) === undefined) continue;
      const known = (operation(key)?.parameters ?? []).filter((p) => p.in === 'query').map((p) => p.name);
      if (names === null) out.push(`${key}: the query is not written where it can be read`);
      for (const name of names ?? []) if (!known.includes(name)) out.push(`${key}: no query "${name}"`);
    }
    const plains = [...readText(join(SRC, 'api', 'client.ts')).matchAll(/\$\{API_PREFIX\}\/([a-z-]+)/g)];
    expect(plains.length).toBeGreaterThan(1);
    for (const [, plain = ''] of plains) {
      if (![...operations.keys()].some((k) => k === `GET /${plain}` || k === `GET /${plain}/{}`)) out.push(`GET /${plain}: not the kernel's`);
    }
    expect(out).toEqual([]);
  });
});

// ---------------------------------------------------------------- the mock kernel's answers against the document

/** What is wrong with a value the mock answered, as the kernel's schema sees it. */
function wrong(value: unknown, schema: Schema, at: string): string[] {
  const all = alternatives(schema);
  if (all.some(isAny)) return [];
  const kind = value === null ? 'null' : Array.isArray(value) ? 'array' : typeof value;
  const s = all.find((x) => sameKind(kind, x));
  if (s === undefined) return [`${at}: ${kind}`];
  if (Array.isArray(value)) return value.flatMap((v) => wrong(v, s.items ?? {}, `${at}[]`));
  if (value === null || typeof value !== 'object') return [];
  const out = (s.required ?? []).filter((n) => !(n in value)).map((n) => `${at}.${n}: missing`);
  for (const [name, v] of Object.entries(value)) {
    // A map the document says nothing about, such as the settings' values, takes any name.
    const free = s.additionalProperties ?? (s.properties === undefined ? true : undefined);
    const field = s.properties?.[name] ?? (typeof free === 'object' ? free : free === true ? {} : undefined);
    if (field === undefined) {
      if (LATER_FIELDS[`.source.${name}`] === undefined || !at.endsWith('.source')) out.push(`${at}.${name}: the kernel has no such field`);
    } else if (v !== undefined) out.push(...wrong(v, field, `${at}.${name}`));
  }
  return out;
}

const WRITE = { 'X-Window': '1', 'Content-Type': 'application/json' };

async function ask(kernel: MockKernel, method: string, template: string, path: string, out: Set<string>, body?: unknown): Promise<unknown> {
  const init: RequestInit = { method, headers: { 'X-Window': '1', 'Content-Type': typeof body === 'string' ? 'text/plain' : 'application/json' } };
  if (body !== undefined) init.body = typeof body === 'string' ? body : JSON.stringify(body);
  const res = await kernel.fetch(`${PREFIX}${path}`, init);
  const answer: unknown = await res.json();
  if (method === 'GET' && !res.ok) out.add(`${method} ${path}: not read, ${res.status}`);
  const op = operation(`${method} ${template}`);
  if (res.ok && op !== undefined) for (const p of wrong(answer, answerSchema(op) ?? {}, `${method} ${template} ->`)) out.add(p);
  return answer;
}

function firstId(answer: unknown): string {
  const item = (answer as { items?: { id: string }[] }).items?.[0];
  return item?.id ?? '';
}

describe('the mock kernel', () => {
  it.each(['default', 'busy', 'empty', 'firstRun', 'paused'] as const)('answers every read as the kernel would (%s)', async (scenario) => {
    const kernel = createMockKernel({ scenario });
    const out = new Set<string>();
    const got = async (path: string): Promise<unknown> => (await kernel.fetch(`${PREFIX}${path}`)).json() as Promise<unknown>;
    // One of each thing a path can name. A draft and a proposal are made, where there is a project to make them for.
    const project = firstId(await got('/projects'));
    let draft = '';
    if (project !== '') {
      const made = await kernel.fetch(`${PREFIX}/drafts`, { method: 'POST', headers: WRITE, body: JSON.stringify({ project, text: 'Add a page that lists every recipe by season' }) });
      draft = ((await made.json()) as { id?: string }).id ?? '';
      await kernel.fetch(`${PREFIX}/projects/${project}/onboard`, { method: 'POST', headers: WRITE });
    }
    const ids: Record<string, string> = {
      projects: project,
      drafts: draft,
      tickets: kernel.state.tickets[0]?.id ?? '',
      runs: firstId(await got('/runs')),
      attempts: kernel.state.tickets.flatMap((t) => t.attempts)[0]?.id ?? '',
      incidents: firstId(await got('/incidents')),
    };
    const unread: string[] = [];
    let asked = 0;
    for (const { key } of endpoints()) {
      if (!key.startsWith('GET ') || operation(key) === undefined) continue;
      const template = key.slice(4);
      const id = template.includes('{id}') ? (ids[template.split('/')[1] ?? ''] ?? '') : null;
      if (id === '') {
        unread.push(template);
        continue;
      }
      await ask(kernel, 'GET', template, template.replace('{id}', id ?? ''), out);
      asked += 1;
    }
    for (const t of kernel.state.tickets) {
      await ask(kernel, 'GET', '/tickets/{id}', `/tickets/${t.id}`, out);
      await ask(kernel, 'GET', '/tickets/{id}/diff', `/tickets/${t.id}/diff`, out);
      for (const a of t.attempts) await ask(kernel, 'GET', '/attempts/{id}', `/attempts/${a.id}`, out);
    }
    expect(asked).toBeGreaterThan(25);
    // With the usual seed every read has something to read.
    if (scenario === 'default' || scenario === 'busy' || scenario === 'paused') expect(unread).toEqual([]);
    expect([...out]).toEqual([]);
  });

  it('answers the changes a person makes as the kernel would', async () => {
    const kernel = createMockKernel();
    const out = new Set<string>();
    const post = (template: string, path: string, body?: unknown) => ask(kernel, 'POST', template, path, out, body);
    const draft = (text: string) => post('/drafts', '/drafts', { project: 'my-site', text }) as Promise<{ id: string }>;
    await draft('make it better');
    const ready = await draft('Add a page that lists every recipe by season');
    await post('/drafts/{id}/start', `/drafts/${ready.id}/start`);
    await post('/projects/{id}/onboard', '/projects/my-site/onboard');
    await post('/projects/{id}/onboard/accept', '/projects/my-site/onboard/accept');
    await post('/pause', '/pause');
    await post('/resume', '/resume');
    const setup = (body: object) => post('/setup/{step}', '/setup/runtime', { step: 'runtime', ...body });
    await setup({ action: 'add_account', option: 'claude-code.api_key', fields: { api_key: 'a-made-up-key' }, accept_terms: true });
    await setup({ action: 'sign_in', option: 'claude-code.subscription', accept_terms: true });
    await ask(kernel, 'GET', '/setup', '/setup', out);
    await ask(kernel, 'PUT', '/secrets/{name}', '/secrets/runtime.main.api_key', out, 'another-made-up-key');
    expect([...out]).toEqual([]);
  });
});
