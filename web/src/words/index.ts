// The words API. `t('home.ask.button')` returns the string, with `{name}` placeholders filled in and a
// theme pack's [copy] overrides applied on top. `useWords()` re-renders when the overrides change.
import { useSyncExternalStore } from 'react';
import { table } from './table.ts';
import type { Level } from './define.ts';

export { table, wordFiles } from './table.ts';
export type { Level } from './define.ts';

export type WordKey = keyof typeof table;

type Placeholders<T extends string> = T extends `${string}{${infer N}}${infer R}` ? N | Placeholders<R> : never;
type VarsOf<K extends WordKey> = Placeholders<(typeof table)[K]['text']>;
type VarArgs<K extends WordKey> = [VarsOf<K>] extends [never] ? [] : [vars: Record<VarsOf<K>, string | number>];

type PluralBase<K extends string = WordKey> = K extends `${infer B}.one` ? B : never;
export type PluralKey = PluralBase;

const NUMBER_WORDS = ['zero', 'one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight', 'nine', 'ten', 'eleven', 'twelve'];

/** A count as a word up to twelve ("three"), as figures beyond. */
export function numberWord(n: number): string {
  return Number.isInteger(n) && n >= 0 && n <= 12 ? (NUMBER_WORDS[n] ?? String(n)) : String(n);
}

function capital(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

// ---------------------------------------------------------------- copy overrides ([copy] in a theme pack)

let overrides: ReadonlyMap<string, string> = new Map();
let version = 0;
const listeners = new Set<() => void>();

function placeholdersOf(text: string): string[] {
  return [...text.matchAll(/\{([A-Za-z_]+)\}/g)].map((m) => m[1] ?? '').sort();
}

/**
 * Applies a pack's [copy] table. A key matches a word key exactly or with dots written as underscores
 * (`home_need_approve`). An override that changes the placeholders is ignored: it could not be filled in.
 * Returns the keys that were ignored, with the reason.
 */
export function setCopy(copy: Readonly<Record<string, string>>): { key: string; reason: string }[] {
  const byFlat = new Map<string, string>();
  for (const k of Object.keys(table)) byFlat.set(k.replace(/[.-]/g, '_'), k);
  const next = new Map<string, string>();
  const ignored: { key: string; reason: string }[] = [];
  for (const [k, v] of Object.entries(copy)) {
    const full = k in table ? k : byFlat.get(k);
    if (full === undefined) {
      ignored.push({ key: k, reason: 'unknown key' });
      continue;
    }
    const original = (table as Record<string, { text: string }>)[full]?.text ?? '';
    if (placeholdersOf(original).join() !== placeholdersOf(v).join()) {
      ignored.push({ key: k, reason: 'placeholders differ' });
      continue;
    }
    next.set(full, v);
  }
  overrides = next;
  version += 1;
  listeners.forEach((l) => {
    l();
  });
  return ignored;
}

export function clearCopy(): void {
  setCopy({});
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
}

// ---------------------------------------------------------------- lookup

function raw(key: string): string {
  const o = overrides.get(key);
  if (o !== undefined) return o;
  return (table as Record<string, { text: string }>)[key]?.text ?? key;
}

function fill(text: string, vars: Record<string, string | number> | undefined): string {
  if (vars === undefined) return text;
  return text.replace(/\{([A-Za-z_]+)\}/g, (whole, name: string) => {
    const v = vars[name];
    return v === undefined ? whole : String(v);
  });
}

/** The words for a key. Placeholders are checked at compile time. */
export function t<K extends WordKey>(key: K, ...args: VarArgs<K>): string {
  return fill(raw(key), args[0]);
}

/**
 * A key with `.one` and `.other` forms. `{n}`, `{n_word}` ("three") and `{N_word}` ("Three") are filled in
 * from `n`; pass any other placeholders in `vars`.
 */
export function tn(base: PluralKey, n: number, vars: Record<string, string | number> = {}): string {
  const key = n === 1 ? `${base}.one` : `${base}.other`;
  return fill(raw(key), { n, n_word: numberWord(n), N_word: capital(numberWord(n)), ...vars });
}

/** The words of any key, for data that carries a key (error codes, section ids). Falls back to the key. */
export function tk(key: string, vars?: Record<string, string | number>): string {
  return fill(raw(key), vars);
}

export function hasWord(key: string): boolean {
  return key in table;
}

export function levelOf(key: WordKey): Level {
  return table[key].level;
}

/** The hook components use. It re-renders them when the copy overrides change. */
export function useWords(): { t: typeof t; tn: typeof tn; tk: typeof tk } {
  useSyncExternalStore(subscribe, () => version);
  return { t, tn, tk };
}
