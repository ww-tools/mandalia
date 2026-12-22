// The four string lints, each with a failing and a passing fixture (scripts/fixtures/lint).
// enforces: U2, U3, A21, A26
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { lintJsxText, lintLiteralColours, lintReadingLevel, lintWordsAndFiles, sentencesOf, wordCount } from './lint-lib.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const read = (kind, name) => fs.readFileSync(path.join(here, 'fixtures', 'lint', kind, name), 'utf8');
const words = (kind) => JSON.parse(read(kind, 'words.json'));

describe('words and files lint', () => {
  it('passes plain Simple words, and lets Advanced strings use the engine words', () => {
    expect(lintWordsAndFiles(words('pass'))).toEqual([]);
  });
  it('refuses engine words, file names, commands, flags and variables in Simple strings', () => {
    const rules = new Map(lintWordsAndFiles(words('fail')).map((p) => [p.key, p.rule]));
    expect(rules.get('fixture.bad.ticket')).toBe('engine-word');
    expect(rules.get('fixture.bad.merge')).toBe('engine-word');
    expect(rules.get('fixture.bad.file')).toBe('file-name');
    expect(rules.get('fixture.bad.command')).toBe('command-line');
    expect(rules.get('fixture.bad.flag')).toBe('command-line');
    expect(rules.get('fixture.bad.env')).toBe('variable');
  });
});

describe('reading level lint', () => {
  it('passes sentences of 25 words or fewer', () => {
    expect(lintReadingLevel(words('pass'))).toEqual([]);
  });
  it('refuses a longer sentence and names how long it was', () => {
    const problems = lintReadingLevel(words('fail'));
    expect(problems.map((p) => p.key)).toEqual(['fixture.bad.long']);
    expect(problems[0]?.message).toMatch(/has \d+ words \(the most is 25\)/);
  });
  it('counts a placeholder as one word and splits at full stops', () => {
    expect(sentencesOf('One two. Three {name} four.')).toEqual(['One two.', 'Three x four.']);
    expect(wordCount('Three x four.')).toBe(3);
  });
});

describe('literal colour lint', () => {
  it('passes a stylesheet that only reads --ui- values', () => {
    expect(lintLiteralColours([{ file: 'ok.css', text: read('pass', 'ok.css') }])).toEqual([]);
  });
  it('refuses colours, a font family, a pixel radius, a shadow and a gradient', () => {
    const rules = lintLiteralColours([{ file: 'bad.css', text: read('fail', 'bad.css') }]).map((p) => p.rule);
    expect(rules).toEqual(['hex-colour', 'colour-function', 'font-family', 'pixel-radius', 'shadow', 'gradient']);
  });
});

describe('text-in-components lint', () => {
  it('passes a component whose text comes from the words table', () => {
    expect(lintJsxText([{ file: 'ok.tsx', text: read('pass', 'ok.tsx') }])).toEqual([]);
  });
  it('refuses inline text, string children and text attributes', () => {
    const rules = lintJsxText([{ file: 'bad.tsx', text: read('fail', 'bad.tsx') }]).map((p) => p.rule);
    expect(rules).toEqual(['jsx-attribute', 'jsx-text', 'jsx-string', 'jsx-attribute']);
  });
});
