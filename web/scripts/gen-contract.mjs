// Writes CONTRACT.md: the complete, field-level statement of what the Rust side has to serve to this interface.
// It is contract-notes.md (the decisions, written by hand) followed by what is generated from the source, so it cannot
// drift: the endpoint table and the event-kind prefixes read from the code, and the type files verbatim.
// `--check` fails when CONTRACT.md differs from what this would write now.
import { existsSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const src = join(root, 'src');
const read = (p) => readFileSync(join(root, p), 'utf8').replace(/\r\n/g, '\n').trimEnd();

function files(dir) {
  const out = [];
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) out.push(...files(path));
    else if (/\.(ts|tsx)$/.test(name)) out.push(path);
  }
  return out;
}

// ---- the endpoint table, from `interface Endpoints`
const types = read('src/api/types.ts');
const start = types.indexOf('export interface Endpoints {');
const body = types.slice(start, types.indexOf('\n}', start));
const rows = [...body.matchAll(/^ {2}'([A-Z]+ [^']+)': \{ (?:body: ([^;]+); )?res: ([^}]+) \};$/gm)].map((m) => `| \`${m[1]}\` | ${m[2] === undefined ? '' : `\`${m[2].trim()}\``} | \`${m[3].trim()}\` |`);
if (rows.length < 70) throw new Error(`only ${rows.length} endpoints found in types.ts`);

// ---- the event-kind prefixes the views refresh on
const prefixes = new Set();
for (const f of files(src)) {
  const rel = relative(src, f).split(sep).join('/');
  if (/\.test\.tsx?$/.test(rel) || rel.startsWith('api/mock/')) continue;
  for (const m of readFileSync(f, 'utf8').matchAll(/refreshOn: \[([^\]]*)\]/g)) for (const p of (m[1] ?? '').matchAll(/'([^']+)'/g)) prefixes.add(p[1]);
}

const text = `${read('contract-notes.md')}

## Every endpoint

Base address \`/api/v1\`. Every call sends the session cookie (same origin). A call that changes something also sends \`X-Window: 1\`
and an \`Idempotency-Key\`. An error is \`{ code, message }\` (\`problems\` for \`validation_failed\`) with the code in \`ERROR_CODES\`.
Lists are \`Page<T>\` (\`?after=&limit=\`). \`GET /stream\` is the event stream (server-sent events, below). \`GET /modules/{id}/<entry>\` serves
a module's UI files (note 37). The body of \`PUT /secrets/{name}\` is the raw value as \`text/plain\`.

| Endpoint | Body | Answer |
|---|---|---|
${rows.join('\n')}

## The event stream

\`GET /stream\` sends audit events as \`data: {type: "audit", seq, kind, stream, at, summary}\` with \`id: <seq>\`, and ticks as \`event: tick\`.
After a drop the client reconnects with \`Last-Event-ID\` and the kernel replays everything after it. The views read again when the
kind of an event starts with one of these prefixes (found in the source): ${[...prefixes].sort().map((p) => `\`${p}\``).join(', ')}.

## Controls

\`src/app/controls.ts\` lists every control that changes something with the call it makes; \`GET /parity\` rows name them as \`control\`.
A test keeps the list equal to the calls the source makes (spec 11-app U1).

## Field-level types of the kernel API

This is \`src/api/types.ts\`, word for word. The interface and the mock kernel are written against it.

\`\`\`ts
${types}
\`\`\`

## Field-level types of the setup server

This is \`src/views/setup/types.ts\`, word for word. Fields marked optional are proposals; the interface works without them.

\`\`\`ts
${read('src/views/setup/types.ts')}
\`\`\`

## The host context of extensions

This is \`src/extensions/host-context.ts\`, word for word (it is also published as \`extension-types/mandalia-extension.d.ts\`).

\`\`\`ts
${read('src/extensions/host-context.ts')}
\`\`\`
`;

const out = join(root, 'CONTRACT.md');
if (process.argv.includes('--check')) {
  if (!existsSync(out) || readFileSync(out, 'utf8').replace(/\r\n/g, '\n') !== text) {
    console.error('stale: CONTRACT.md (run: npm run gen)');
    process.exit(1);
  }
} else {
  writeFileSync(out, text);
  console.log(`wrote CONTRACT.md (${rows.length} endpoints)`);
}
