// The parity seed (spec 11-app U1) agrees with the calls the interface really makes.
// enforces: U1
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, sep } from 'node:path';
import { describe, expect, it } from 'vitest';
import { CONTROLS, NO_CONTROL, SETUP_CONTROLS } from './controls.ts';

const SRC = join(import.meta.dirname, '..');

function sources(dir: string): string[] {
  const out: string[] = [];
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) out.push(...sources(path));
    else if (/\.(ts|tsx)$/.test(name)) out.push(path);
  }
  return out;
}

/** Files that make calls for the interface: not tests, not the mock kernel, not the types, not this table. */
const callers = sources(SRC).filter((f) => {
  const rel = relative(SRC, f).split(sep).join('/');
  return !/\.test\.tsx?$/.test(rel) && !rel.startsWith('api/mock/') && !rel.startsWith('test/') && !rel.startsWith('words/') && rel !== 'api/types.ts' && rel !== 'app/controls.ts' && !rel.endsWith('mock-server.ts') && !rel.endsWith('preview.tsx');
});

const KEY = /'((?:GET|POST|PUT|PATCH|DELETE) \/[^']*)'/g;
const used = new Set<string>();
for (const f of callers) for (const m of readFileSync(f, 'utf8').matchAll(KEY)) used.add(m[1] ?? '');

const types = readFileSync(join(SRC, 'api', 'types.ts'), 'utf8');
const endpoints = [...types.slice(types.indexOf('export interface Endpoints')).matchAll(/^ {2}'((?:GET|POST|PUT|PATCH|DELETE) \/[^']*)':/gm)].map((m) => m[1] ?? '');
const writes = endpoints.filter((k) => !k.startsWith('GET '));

describe('the control table (parity seed)', () => {
  it('has unique ids of the form view.thing, and every control makes a call', () => {
    const ids = CONTROLS.map((x) => x.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const x of CONTROLS) {
      expect(x.id, x.id).toMatch(/^[a-z]+(\.[a-z_]+)+$/);
      expect(x.does.length, x.id).toBeGreaterThan(3);
      expect(x.calls.length, x.id).toBeGreaterThan(0);
    }
  });

  it('reads every endpoint of the contract', () => {
    expect(endpoints.length).toBeGreaterThan(70);
  });

  it('covers every endpoint that changes something, with a control or a reason it has none', () => {
    const covered = new Set<string>([...CONTROLS.flatMap((x) => x.calls), ...NO_CONTROL.map((x) => x.call)]);
    expect(writes.filter((k) => !covered.has(k))).toEqual([]);
    for (const n of NO_CONTROL) expect(n.reason.length, n.call).toBeGreaterThan(20);
  });

  it('lists only calls that the interface really makes', () => {
    const listed = new Set<string>(CONTROLS.flatMap((x) => x.calls));
    expect([...listed].filter((k) => !used.has(k))).toEqual([]);
  });

  it('has a control for every state-changing call in the source', () => {
    const listed = new Set<string>(CONTROLS.flatMap((x) => x.calls));
    const unlisted = [...used].filter((k) => !k.startsWith('GET ') && !listed.has(k));
    expect(unlisted).toEqual([]);
  });

  it('does not call an endpoint that is not in the contract', () => {
    expect([...used].filter((k) => !endpoints.includes(k))).toEqual([]);
  });

  it('answers every control id that the mock parity table names', async () => {
    const { mockClient } = await import('../test/render.tsx');
    const { client } = mockClient();
    const table = await client.call('GET /parity');
    const ids = new Set(CONTROLS.map((x) => x.id));
    for (const row of table.rows) if (row.control !== null) expect(ids.has(row.control), `${row.command} names ${row.control}`).toBe(true);
  });
});

describe('the setup controls', () => {
  it('match the setup server addresses the pages call', () => {
    const client = readFileSync(join(SRC, 'views', 'setup', 'client.ts'), 'utf8');
    const calls = new Set([...client.matchAll(/call\('(\/api\/[a-z/]+)'/g)].map((m) => m[1] ?? ''));
    calls.delete('/api/state');
    const listed = new Set(SETUP_CONTROLS.flatMap((x) => x.calls));
    expect([...calls].filter((a) => !listed.has(a))).toEqual([]);
    expect([...listed].filter((a) => !calls.has(a))).toEqual([]);
    const ids = SETUP_CONTROLS.map((x) => x.id);
    expect(new Set(ids).size).toBe(ids.length);
  });
});
