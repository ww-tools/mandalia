// Runs the four string lints over the real sources: `node scripts/lint-all.mjs [words|reading|colours|jsx]`.
// Exit code 1 when any problem is found. Run by `npm run check`.
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { colourSources, jsxSources, lintJsxText, lintLiteralColours, lintReadingLevel, lintWordsAndFiles } from './lint-lib.mjs';
import { someOf } from './read.ts';
import { table } from '../src/words/table.ts';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const src = path.join(root, 'src');
const entries = Object.entries(table).map(([key, def]) => ({ key, text: def.text, level: def.level }));
someOf(entries.filter((e) => e.level === 'simple'), 'Simple word', 'src/words/table.ts');

const lints = {
  words: { title: 'words and files (U2, U3)', run: () => lintWordsAndFiles(entries) },
  reading: { title: 'reading level (A21)', run: () => lintReadingLevel(entries) },
  colours: { title: 'literal colours, fonts, radii (A26)', run: () => lintLiteralColours(colourSources(src)) },
  jsx: { title: 'text written inside components (U1)', run: () => lintJsxText(jsxSources(src)) },
};

const wanted = process.argv.slice(2);
const names = wanted.length === 0 ? Object.keys(lints) : wanted;
let failed = 0;
for (const name of names) {
  const lint = lints[name];
  if (lint === undefined) {
    console.error(`no such lint: ${name}`);
    process.exit(2);
  }
  const problems = lint.run();
  if (problems.length === 0) {
    console.log(`ok    ${lint.title}`);
    continue;
  }
  failed += problems.length;
  console.log(`FAIL  ${lint.title}: ${problems.length} problem${problems.length === 1 ? '' : 's'}`);
  for (const p of problems) console.log(`      ${p.file === undefined ? p.key : `${p.file}:${p.line}`}  ${p.rule}: ${p.message}`);
}
process.exit(failed === 0 ? 0 : 1);
