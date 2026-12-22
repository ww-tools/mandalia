// enforces: U1 (one words table), U2, U3 (Simple strings use plain words), A21 (short sentences)
import { describe, expect, it } from 'vitest';
import { clearCopy, hasWord, levelOf, numberWord, setCopy, t, table, tk, tn, wordFiles } from './index.ts';

describe('the words table', () => {
  it('has keys that start with the namespace of their file, and none twice', () => {
    const seen = new Set<string>();
    for (const f of wordFiles) {
      for (const key of Object.keys(f.words)) {
        expect(key.startsWith(f.prefix), `${key} is in ${f.file}`).toBe(true);
        expect(seen.has(key), `${key} appears twice`).toBe(false);
        seen.add(key);
      }
    }
    expect(seen.size).toBe(Object.keys(table).length);
  });

  it('has an .other for every .one', () => {
    for (const key of Object.keys(table)) {
      if (key.endsWith('.one')) expect(hasWord(key.replace(/\.one$/, '.other')), key).toBe(true);
    }
  });

  it('has a level on every string', () => {
    for (const key of Object.keys(table) as (keyof typeof table)[]) expect(['simple', 'advanced']).toContain(levelOf(key));
  });
});

describe('filling in words', () => {
  it('fills placeholders', () => {
    expect(t('home.need.on_project', { project: 'my-site' })).toBe('on my-site');
  });
  it('spells small numbers and chooses one or other', () => {
    expect(numberWord(3)).toBe('three');
    expect(tn('home.need.title', 1)).toBe('One thing is waiting for you');
    expect(tn('home.need.title', 3)).toBe('Three things are waiting for you');
  });
  it('falls back to the key for a key it does not know', () => {
    expect(tk('no.such.key')).toBe('no.such.key');
  });
});

describe('a pack [copy] table', () => {
  it('replaces a string, by key or with dots as underscores, and can be cleared', () => {
    expect(setCopy({ home_need_approve: 'Yes, go' })).toEqual([]);
    expect(t('home.need.approve')).toBe('Yes, go');
    clearCopy();
    expect(t('home.need.approve')).toBe('Approve');
  });
  it('ignores an override that would change the placeholders, or names no key', () => {
    const ignored = setCopy({ 'home.need.on_project': 'at {place}', 'no.such': 'x' });
    expect(ignored.map((i) => i.reason).sort()).toEqual(['placeholders differ', 'unknown key']);
    expect(t('home.need.on_project', { project: 'p' })).toBe('on p');
  });
});
