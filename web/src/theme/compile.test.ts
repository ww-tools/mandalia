// enforces: A26 (a pack that fails contrast is refused, with the measured ratio), A22 (twelve packs, all pass)
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'smol-toml';
import { describe, expect, it } from 'vitest';
import { compilePack, contrastRatio, parseColour } from './compile.ts';
import { builtinIds, builtinPack } from './packs.ts';

const themes = join(import.meta.dirname, '..', '..', 'themes');
const day = parse(readFileSync(join(themes, 'pink-and-cream-day.toml'), 'utf8')) as Record<string, Record<string, unknown>>;

function withColour(key: string, value: string): unknown {
  const copy = structuredClone(day);
  const color = copy['color'];
  if (color === undefined) throw new Error('fixture has no color table');
  color[key] = value;
  return copy;
}

describe('colour maths', () => {
  it('measures black on white as 21 to 1', () => {
    const black = parseColour('#000000');
    const white = parseColour('#ffffff');
    expect(black).not.toBeNull();
    expect(white).not.toBeNull();
    if (black === null || white === null) return;
    expect(contrastRatio(black, white)).toBeCloseTo(21, 5);
  });
  it('reads rgba() and short hex', () => {
    expect(parseColour('#fff')).toEqual({ r: 255, g: 255, b: 255, a: 1 });
    expect(parseColour('rgba(120, 78, 46, 0.11)')?.a).toBeCloseTo(0.11);
    expect(parseColour('not a colour')).toBeNull();
  });
});

describe('compiling a pack', () => {
  it('turns the colour table into --ui- properties', () => {
    const res = compilePack(day);
    expect(res.ok).toBe(true);
    if (!res.ok) return;
    expect(res.css).toContain('--ui-surface-ground: #fffaf4;');
    expect(res.css).toContain('--ui-size-base: 16px;');
    expect(res.css).toContain('--ui-btn-hover: #f7bfcf;');
  });

  it('refuses a pack whose text is too faint, and says the ratio it measured', () => {
    const res = compilePack(withColour('ink_muted', '#d8ccb7'));
    expect(res.ok).toBe(false);
    if (res.ok) return;
    const problem = res.problems.find((p) => p.key === 'color.ink_muted on color.surface_ground');
    expect(problem?.kind).toBe('contrast');
    expect(problem?.required).toBe(4.5);
    expect(problem?.ratio).toBeLessThan(4.5);
    expect(problem?.message).toMatch(/measures \d+\.\d\d:1; 4\.5:1 is required\./);
  });

  it('refuses a pack that misses a colour or has one that is not a colour', () => {
    const missing = structuredClone(day);
    delete missing['color']?.['ink'];
    const a = compilePack(missing);
    expect(a.ok).toBe(false);
    if (!a.ok) expect(a.problems.some((p) => p.kind === 'missing' && p.key === 'color.ink')).toBe(true);
    const b = compilePack(withColour('ink', 'red-ish'));
    expect(b.ok).toBe(false);
    if (!b.ok) expect(b.problems.some((p) => p.kind === 'invalid' && p.key === 'color.ink')).toBe(true);
  });
});

describe('the built-in packs', () => {
  const ids = builtinIds();
  it('are twelve: six sets, each by day and by lamplight', () => {
    expect(ids).toHaveLength(12);
    expect(ids.filter((i) => i.endsWith('-day'))).toHaveLength(6);
    expect(ids.filter((i) => i.endsWith('-lamplight'))).toHaveLength(6);
  });
  it.each(ids)('%s passes every contrast check', (id) => {
    const res = builtinPack(id);
    expect(res?.ok).toBe(true);
    if (res?.ok === true) {
      expect(res.checks.every((c) => c.pass)).toBe(true);
      expect(Math.min(...res.checks.filter((c) => c.role === 'text').map((c) => c.ratio))).toBeGreaterThanOrEqual(4.5);
    }
  });
  it.each(ids)('%s matches its golden file in themes/expected', (id) => {
    const res = builtinPack(id);
    expect(res?.ok).toBe(true);
    if (res?.ok !== true) return;
    expect(res.css).toBe(readFileSync(join(themes, 'expected', `${id}.css`), 'utf8'));
    const golden = JSON.parse(readFileSync(join(themes, 'expected', `${id}.json`), 'utf8')) as { checks: { fg: string; bg: string; ratio: number }[] };
    expect(res.checks.map((c) => [c.fg, c.bg, c.ratio])).toEqual(golden.checks.map((c) => [c.fg, c.bg, c.ratio]));
  });
  it('has a golden file for every pack and no other', () => {
    const files = readdirSync(join(themes, 'expected')).filter((f) => f.endsWith('.css')).map((f) => f.replace('.css', ''));
    expect(files.sort()).toEqual([...ids].sort());
  });
});
