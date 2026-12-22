// The twelve built-in packs, compiled in the browser from the same TOML files the kernel compiles in Rust.
import { parse } from 'smol-toml';
import { compilePack } from './compile.ts';
import type { CompileResult } from './compile.ts';

const raw = import.meta.glob<string>('../../themes/*.toml', { query: '?raw', import: 'default', eager: true });

export const COLOUR_SETS = [
  'pink-and-cream',
  'gold-and-rose',
  'strawberries-and-cream',
  'sage-and-cream',
  'plum-and-blush',
  'linen-and-ink',
] as const;
export type ColourSet = (typeof COLOUR_SETS)[number];

export function isColourSet(id: string): id is ColourSet {
  return (COLOUR_SETS as readonly string[]).includes(id);
}

export function packId(set: ColourSet, mode: 'day' | 'eve'): string {
  return `${set}-${mode === 'eve' ? 'lamplight' : 'day'}`;
}

const compiled = new Map<string, CompileResult>();

/** The compiled pack with this id, or undefined when no built-in has it. */
export function builtinPack(id: string): CompileResult | undefined {
  const cached = compiled.get(id);
  if (cached !== undefined) return cached;
  const entry = Object.entries(raw).find(([path]) => path.endsWith(`/${id}.toml`));
  if (entry === undefined) return undefined;
  const result = compilePack(parse(entry[1]));
  compiled.set(id, result);
  return result;
}

export function builtinIds(): string[] {
  return Object.keys(raw)
    .map((p) => p.replace(/^.*\//, '').replace(/\.toml$/, ''))
    .sort();
}
