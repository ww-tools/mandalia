// The four string lints, as functions. Each takes plain data and returns a list of problems, so a test can feed
// it a failing fixture and a passing one. The command-line wrappers are lint-all.mjs and the lint-*.mjs files.
//
//   words-and-files    U2/U3  a Simple string uses none of the engine's words, no file name, command line or variable
//   reading-level      A21    a Simple string has at most 25 words in every sentence
//   literal-colours    A26    no literal colour, font family, pixel radius, shadow or gradient outside theme files
//   jsx-text           U1     no user-visible text written inline in a component; it comes from the words table
import fs from 'node:fs';
import path from 'node:path';
import ts from 'typescript';

export const MAX_SENTENCE_WORDS = 25;

/** The engine's words (spec 11-app section 2): never in a Simple string. */
export const ENGINE_WORDS = [
  'ticket',
  'tickets',
  'criteria',
  'criterion',
  'gate',
  'gates',
  'pipeline',
  'pipelines',
  'forge',
  'forges',
  'runtime',
  'runtimes',
  'profile',
  'profiles',
  'merge',
  'merged',
  'merging',
  'merges',
  'incident',
  'incidents',
  'runner',
  'runners',
  'kernel',
  'parked',
  'todo',
  'todos',
  'idempotency',
  'sandbox',
  'daemon',
];

const FILE_NAME = /\b[\w-]+\.(?:toml|json|ts|tsx|js|mjs|cjs|css|md|ya?ml|sh|ps1|exe|log|txt|env|lock|rs)\b/i;
const COMMAND = /`|--[a-z][\w-]*|\b(?:npm|npx|git|cargo|docker|curl|sudo|chmod|pnpm|node)\s+[a-z-]/i;
const ENV_VAR = /\b[A-Z][A-Z0-9]*_[A-Z0-9_]+\b|\$[A-Z_]{3,}\b|%[A-Z_]{3,}%/;

/** Placeholders such as {name} or {N_word} stand for one word and carry no engine words of their own. */
function withoutPlaceholders(text) {
  return text.replace(/\{[A-Za-z_]+\}/g, 'x');
}

/** @param {{key: string, text: string, level: string}[]} entries */
export function lintWordsAndFiles(entries) {
  const problems = [];
  for (const e of entries) {
    if (e.level !== 'simple') continue;
    const text = withoutPlaceholders(e.text);
    const lower = text.toLowerCase();
    for (const w of ENGINE_WORDS) {
      if (new RegExp(`(^|[^a-z])${w}($|[^a-z])`).test(lower)) problems.push({ key: e.key, rule: 'engine-word', message: `uses the engine word "${w}"` });
    }
    if (FILE_NAME.test(text)) problems.push({ key: e.key, rule: 'file-name', message: 'names a file' });
    if (COMMAND.test(text)) problems.push({ key: e.key, rule: 'command-line', message: 'contains a command line' });
    if (ENV_VAR.test(text)) problems.push({ key: e.key, rule: 'variable', message: 'names an environment variable' });
  }
  return problems;
}

/** Splits at a full stop, question mark or exclamation mark that ends a word and is followed by a space or the end. */
export function sentencesOf(text) {
  return withoutPlaceholders(text)
    .split(/(?<=[.!?])\s+/)
    .map((x) => x.trim())
    .filter((x) => x !== '');
}

export function wordCount(sentence) {
  return sentence.split(/\s+/).filter((w) => /[\p{L}\p{N}]/u.test(w)).length;
}

export function lintReadingLevel(entries) {
  const problems = [];
  for (const e of entries) {
    if (e.level !== 'simple') continue;
    for (const sentence of sentencesOf(e.text)) {
      const n = wordCount(sentence);
      if (n > MAX_SENTENCE_WORDS) problems.push({ key: e.key, rule: 'sentence-length', message: `a sentence has ${n} words (the most is ${MAX_SENTENCE_WORDS})` });
    }
  }
  return problems;
}

const COLOUR_RULES = [
  { rule: 'hex-colour', re: /(?<![\w&/])#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{4}|[0-9a-fA-F]{3})(?![\w-])/, message: 'a literal hex colour' },
  { rule: 'colour-function', re: /\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\(/, message: 'a literal colour function' },
  { rule: 'font-family', re: /(?:font-family|fontFamily)\s*:\s*(?!var\(|inherit|initial)['"A-Za-z]/, message: 'a literal font family (use --ui-family-*)' },
  { rule: 'pixel-radius', re: /(?:border-radius|borderRadius)\s*:\s*['"]?\d*\.?\d+px/, message: 'a literal pixel radius (use --ui-radius)' },
  { rule: 'shadow', re: /(?:box-shadow|text-shadow|boxShadow|textShadow|drop-shadow)\s*[:(]\s*(?!none)(?=\S)/, message: 'a shadow (the look has none)' },
  { rule: 'gradient', re: /\b(?:linear|radial|conic)-gradient\(/, message: 'a gradient (the look has none)' },
];

/** @param {{file: string, text: string}[]} files */
export function lintLiteralColours(files) {
  const problems = [];
  for (const f of files) {
    const lines = f.text.split('\n');
    lines.forEach((line, i) => {
      const code = line.replace(/\/\*.*?\*\//g, '').replace(/^\s*\/\/.*$/, '');
      for (const r of COLOUR_RULES) {
        if (r.re.test(code)) problems.push({ file: f.file, line: i + 1, rule: r.rule, message: r.message });
      }
    });
  }
  return problems;
}

const TEXT_ATTRIBUTES = new Set(['aria-label', 'aria-description', 'aria-roledescription', 'aria-placeholder', 'placeholder', 'title', 'alt', 'label', 'summary']);
const HAS_LETTER = /\p{L}/u;

/** @param {{file: string, text: string}[]} files */
export function lintJsxText(files) {
  const problems = [];
  for (const f of files) {
    const sf = ts.createSourceFile(f.file, f.text, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
    const at = (node) => sf.getLineAndCharacterOfPosition(node.getStart(sf)).line + 1;
    const visit = (node) => {
      if (ts.isJsxText(node)) {
        const text = node.getText(sf).replace(/&[a-z]+;|&#\d+;/gi, '');
        if (HAS_LETTER.test(text)) problems.push({ file: f.file, line: at(node), rule: 'jsx-text', message: `text written in a component: "${text.trim().slice(0, 40)}"` });
      } else if (ts.isJsxAttribute(node)) {
        const name = node.name.getText(sf);
        const init = node.initializer;
        if (TEXT_ATTRIBUTES.has(name) && init !== undefined) {
          const literal = ts.isStringLiteral(init) ? init : ts.isJsxExpression(init) && init.expression !== undefined && (ts.isStringLiteral(init.expression) || ts.isNoSubstitutionTemplateLiteral(init.expression)) ? init.expression : null;
          if (literal !== null && HAS_LETTER.test(literal.text)) problems.push({ file: f.file, line: at(node), rule: 'jsx-attribute', message: `${name} written in a component: "${literal.text.slice(0, 40)}"` });
        }
      } else if (ts.isJsxExpression(node) && node.expression !== undefined && (ts.isJsxElement(node.parent) || ts.isJsxFragment(node.parent))) {
        const e = node.expression;
        if ((ts.isStringLiteral(e) || ts.isNoSubstitutionTemplateLiteral(e)) && HAS_LETTER.test(e.text)) {
          problems.push({ file: f.file, line: at(node), rule: 'jsx-string', message: `text written in a component: "${e.text.slice(0, 40)}"` });
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(sf);
  }
  return problems;
}

/** Source files under a folder, skipping the folders and file kinds named. */
export function collect(root, { extensions, skipDirs = [], skip = () => false }) {
  const out = [];
  const walk = (dir) => {
    for (const name of fs.readdirSync(dir)) {
      const full = path.join(dir, name);
      const rel = path.relative(root, full).split(path.sep).join('/');
      if (fs.statSync(full).isDirectory()) {
        if (!skipDirs.includes(name) && !skip(rel)) walk(full);
      } else if (extensions.some((x) => name.endsWith(x)) && !skip(rel)) {
        out.push({ file: rel, text: fs.readFileSync(full, 'utf8') });
      }
    }
  };
  walk(root);
  return out;
}

const isTest = (rel) => /\.test\.[tj]sx?$/.test(rel) || rel.startsWith('test/') || rel.endsWith('test-page.tsx');

/** The sources the colour lint reads: everything under src except theme code, generated data and tests. */
export function colourSources(srcRoot) {
  return collect(srcRoot, {
    extensions: ['.css', '.tsx', '.ts'],
    skip: (rel) => isTest(rel) || rel.startsWith('theme/') || rel.startsWith('about/') || rel === 'mark/peony-data.ts' || rel.startsWith('api/mock/'),
  });
}

/** The sources the JSX lint reads: every component, except the words table and tests. */
export function jsxSources(srcRoot) {
  return collect(srcRoot, { extensions: ['.tsx'], skip: (rel) => isTest(rel) || rel.startsWith('words/') });
}
