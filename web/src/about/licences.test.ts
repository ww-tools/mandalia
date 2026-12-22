// enforces: spec 10 section 3.7 (every bundled face carries its licence, collected by script)
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { FACES } from '../fonts/faces.ts';
import { LICENCES } from './licences.ts';

describe('font licences', () => {
  it.each(FACES.map((f) => f.family))('%s has a licence with its text', (family) => {
    const l = LICENCES.find((x) => x.family === family);
    expect(l).toBeDefined();
    expect(l?.licence).toBe('OFL-1.1');
    expect(l?.text.length ?? 0).toBeGreaterThan(200);
    expect(l?.copyright).toMatch(/Copyright/);
  });

  it('lists no licence for a face that is not bundled', () => {
    expect(LICENCES.map((l) => l.family).sort()).toEqual(FACES.map((f) => f.family).sort());
  });

  it('imports exactly the weights that each face lists', () => {
    const source = readFileSync(join(import.meta.dirname, '..', 'fonts', 'index.ts'), 'utf8');
    for (const f of FACES) {
      for (const w of f.weights) expect(source, `${f.pkg} ${w}`).toContain(`${f.pkg}/latin-${w}.css`);
      if (f.italic) expect(source).toContain(`${f.pkg}/latin-400-italic.css`);
    }
  });
});
