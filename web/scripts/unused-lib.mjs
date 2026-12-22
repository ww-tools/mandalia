// Unused exports and unused files in the interface (spec 09 section 2.3), with the parser of the
// TypeScript compiler that is already installed. `scripts/unused.mjs` runs it.
//
// An export is used when another file imports it by name, takes the whole module (`* as`,
// `import()`, `import.meta.glob`), or passes it on in a way that is itself used; an entry point
// passes on everything it says it passes on. A test is a user like any other, so a module only
// its test imports is not reported. A file is used when an entry point leads to it: a page, a
// test, a tool's configuration or a script that is run.
//
// What it cannot see, on the side of saying nothing: a whole-module import counts every export
// as used; a path built at run time is not followed; exports of generated files are not read.
import ts from 'typescript';

const ENDINGS = ['', '.ts', '.tsx', '.mjs', '/index.ts', '/index.tsx'];

/** `a/b/../c` as `a/c`. */
function normal(path) {
  const parts = [];
  for (const part of path.split('/')) {
    if (part === '..') parts.pop();
    else if (part !== '.' && part !== '') parts.push(part);
  }
  return parts.join('/');
}

function resolve(files, from, specifier) {
  if (!specifier.startsWith('.')) return undefined;
  const base = normal(`${from.split('/').slice(0, -1).join('/')}/${specifier.split('?')[0]}`);
  // A module written `./a.js` may be `a.ts`: the compiler resolves it so.
  const bases = [base, base.replace(/\.(js|mjs|jsx)$/, '')];
  return bases.flatMap((one) => ENDINGS.map((ending) => one + ending)).find((path) => files.has(path));
}

/** The files a `import.meta.glob` pattern names. */
function globbed(files, from, pattern) {
  if (!pattern.startsWith('.')) return [];
  const whole = normal(`${from.split('/').slice(0, -1).join('/')}/${pattern}`);
  const escaped = whole.replace(/[.+?^${}()|[\]\\]/g, '\\$&').replaceAll('**/', '\u0000').replaceAll('*', '[^/]*').replaceAll('\u0000', '(.*/)?');
  const form = new RegExp(`^${escaped}$`);
  return [...files.keys()].filter((path) => form.test(path));
}

const exported = (node) => ts.canHaveModifiers(node) && (ts.getModifiers(node) ?? []).some((m) => m.kind === ts.SyntaxKind.ExportKeyword);
const isDefault = (node) => (ts.getModifiers(node) ?? []).some((m) => m.kind === ts.SyntaxKind.DefaultKeyword);

/** What one file exports, and what it takes from others. */
function read(path, text) {
  const source = ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true);
  const exports = new Map(); // name -> line
  const takes = []; // [specifier, name or '*']
  const passes = []; // `export … from`: [specifier, name there or '*', name here or '*']
  const globs = []; // patterns of `import.meta.glob`
  const lineOf = (node) => source.getLineAndCharacterOfPosition(node.getStart()).line + 1;
  const add = (name, node) => exports.set(name, lineOf(node));

  for (const node of source.statements) {
    if (ts.isExportDeclaration(node)) {
      const from = node.moduleSpecifier?.text;
      const clause = node.exportClause;
      if (clause === undefined) passes.push([from, '*', '*']);
      else if (ts.isNamespaceExport(clause)) {
        passes.push([from, '*', clause.name.text]);
        add(clause.name.text, clause);
      } else {
        for (const one of clause.elements) {
          if (from !== undefined) passes.push([from, (one.propertyName ?? one.name).text, one.name.text]);
          add(one.name.text, one);
        }
      }
    } else if (ts.isExportAssignment(node)) add('default', node);
    else if (exported(node)) {
      if (isDefault(node)) add('default', node);
      else if (ts.isVariableStatement(node)) {
        const names = (binding) => (ts.isIdentifier(binding) ? add(binding.text, binding) : binding.elements.forEach((e) => e.name && names(e.name)));
        node.declarationList.declarations.forEach((d) => names(d.name));
      } else if (node.name !== undefined) add(node.name.text, node);
    }
  }

  const visit = (node) => {
    if (ts.isImportDeclaration(node)) {
      const from = node.moduleSpecifier.text;
      const clause = node.importClause;
      if (clause?.name !== undefined) takes.push([from, 'default']);
      const bindings = clause?.namedBindings;
      if (bindings !== undefined && ts.isNamespaceImport(bindings)) takes.push([from, '*']);
      else bindings?.elements.forEach((e) => takes.push([from, (e.propertyName ?? e.name).text]));
      if (clause === undefined) takes.push([from, '']);
    } else if (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword) {
      const [arg] = node.arguments;
      if (arg !== undefined && ts.isStringLiteralLike(arg)) takes.push([arg.text, '*']);
    } else if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression) && node.expression.name.text === 'glob' && ts.isMetaProperty(node.expression.expression)) {
      const [arg] = node.arguments;
      const patterns = arg === undefined ? [] : ts.isArrayLiteralExpression(arg) ? [...arg.elements] : [arg];
      globs.push(...patterns.filter((one) => ts.isStringLiteralLike(one)).map((one) => one.text));
    } else if (ts.isImportTypeNode(node) && ts.isLiteralTypeNode(node.argument)) {
      let name = node.qualifier;
      while (name !== undefined && ts.isQualifiedName(name)) name = name.left;
      takes.push([node.argument.literal.text, name?.text ?? '*']);
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return { exports, takes, passes, globs };
}

/**
 * @param files  Map of path to text, for every source file.
 * @param entries  paths that are used by being there.
 * @param keep  `path:name` (or a path) to the reason it stays.
 * @returns the problems, one line each.
 */
export function unused(files, entries, keep = {}) {
  const read_ = new Map([...files].map(([path, text]) => [path, read(path, text)]));
  const used = new Map([...files.keys()].map((path) => [path, new Set()]));
  const reached = new Set();
  const queue = [...entries].filter((path) => files.has(path));
  while (queue.length > 0) {
    const path = queue.pop();
    if (reached.has(path)) continue;
    reached.add(path);
    const { takes, passes, globs } = read_.get(path);
    for (const pattern of globs) queue.push(...globbed(files, path, pattern));
    for (const [specifier] of [...takes, ...passes]) {
      const target = specifier === undefined ? undefined : resolve(files, path, specifier);
      if (target !== undefined) queue.push(target);
    }
  }
  for (const [path, { takes, passes, globs }] of read_) {
    for (const pattern of globs) for (const target of globbed(files, path, pattern)) used.get(target).add('*');
    // What an entry point passes on is offered to whatever runs it.
    if (entries.has(path)) for (const [, , here] of passes) used.get(path).add(here);
    for (const [specifier, name] of takes) {
      const target = resolve(files, path, specifier);
      if (target !== undefined && target !== path) used.get(target).add(name);
    }
  }
  // Follow `export … from`: what is used here is used where it comes from.
  for (let changed = true; changed; ) {
    changed = false;
    for (const [path, { passes }] of read_) {
      for (const [specifier, there, here] of passes) {
        const target = specifier === undefined ? undefined : resolve(files, path, specifier);
        if (target === undefined) continue;
        const names = used.get(path);
        const wanted = here === '*' ? [...names] : names.has(here) || names.has('*') ? [there] : [];
        for (const name of wanted) {
          if (!used.get(target).has(name)) {
            used.get(target).add(name);
            changed = true;
          }
        }
      }
    }
  }
  const problems = [];
  const needed = new Set();
  const report = (key, message) => {
    if (keep[key] === undefined) problems.push(message);
    else needed.add(key);
  };
  for (const [path, { exports }] of read_) {
    if (!reached.has(path)) {
      report(path, `${path}: no page, test or script leads to this file`);
      continue;
    }
    if (entries.has(path) || used.get(path).has('*')) continue;
    for (const [name, line] of exports) {
      if (!used.get(path).has(name)) report(`${path}:${name}`, `${path}:${line}: export \`${name}\` is imported by no other file`);
    }
  }
  for (const [key, reason] of Object.entries(keep)) {
    if (!needed.has(key)) problems.push(`the exception \`${key}\` is not needed; remove it`);
    if (reason.trim() === '') problems.push(`the exception \`${key}\` has no reason`);
  }
  return problems;
}
