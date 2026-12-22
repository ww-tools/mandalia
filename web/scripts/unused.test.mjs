// The unused-export check on small trees written here: what it must report, and what it must not.
import { describe, expect, it } from 'vitest';
import { unused } from './unused-lib.mjs';

const run = (files, keep) => unused(new Map(Object.entries(files)), new Set(['src/main.ts']), keep);

describe('unused exports and files', () => {
  it('reports an export nobody imports and a file nothing leads to', () => {
    const problems = run({
      'src/main.ts': "import { used } from './a';\nused();",
      'src/a.ts': 'export function used() {}\nexport const spare = 1;\nexport interface Lost { a: string }',
      'src/orphan.ts': 'export const x = 1;',
    });
    expect(problems).toEqual([
      'src/a.ts:2: export `spare` is imported by no other file',
      'src/a.ts:3: export `Lost` is imported by no other file',
      'src/orphan.ts: no page, test or script leads to this file',
    ]);
  });

  it('follows names passed on, whole-module imports and import types', () => {
    expect(
      run({
        'src/main.ts': "import { one } from './index';\nimport * as all from './b';\nconst c = () => import('./c');\nlet d: import('./d').Kind;",
        'src/index.ts': "export { one } from './a';\nexport * from './e';",
        'src/a.ts': 'export const one = 1;',
        'src/b.ts': 'export const two = 2;',
        'src/c.tsx': 'export default function C() { return null; }',
        'src/d.ts': 'export type Kind = string;',
        'src/e.ts': '',
      }),
    ).toEqual([]);
  });

  it('reports a name passed on to nobody', () => {
    const problems = run({
      'src/main.ts': "import './index';",
      'src/index.ts': "export { one } from './a';",
      'src/a.ts': 'export const one = 1;',
    });
    expect(problems).toContain('src/index.ts:1: export `one` is imported by no other file');
  });

  it('resolves a .js ending, a glob of code files and what an entry passes on', () => {
    expect(
      run({
        'src/main.ts': "import './a.js';\nconst all = import.meta.glob('./packs/*.ts', { eager: true });\nexport { one } from './b';",
        'src/a.ts': '',
        'src/packs/x.ts': 'export const x = 1;',
        'src/b.ts': 'export const one = 1;',
      }),
    ).toEqual([]);
  });

  it('wants a reason for an exception, and the exception to be needed', () => {
    const files = { 'src/main.ts': "import './a';", 'src/a.ts': 'export const one = 1;' };
    expect(run(files, { 'src/a.ts:one': 'a module reads it at run time' })).toEqual([]);
    expect(run(files, { 'src/a.ts:one': ' ' })).toEqual(['the exception `src/a.ts:one` has no reason']);
    expect(run(files, { 'src/a.ts:two': 'why' })[1]).toBe('the exception `src/a.ts:two` is not needed; remove it');
  });
});
