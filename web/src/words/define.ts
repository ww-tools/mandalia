// Helpers that mark a string as Simple (read by a beginner) or Advanced (may use the engine's words).
// No imports: the lint scripts load these files directly with node.

export type Level = 'simple' | 'advanced';

export interface WordDef<T extends string = string> {
  readonly text: T;
  readonly level: Level;
}

/** A Simple string: only the words of spec 11-app section 2; at most 25 words a sentence. Linted. */
export function s<const T extends string>(text: T): WordDef<T> {
  return { text, level: 'simple' };
}

/** An Advanced string: shown only in Advanced views, where the engine's own words are allowed. */
export function adv<const T extends string>(text: T): WordDef<T> {
  return { text, level: 'advanced' };
}
