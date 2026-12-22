// Writes extension-types/mandalia-extension.d.ts: the host context type that module authors compile against
// (spec 05 section 2, "The host context type is generated into a small published types file").
// It is src/extensions/host-context.ts, word for word, under a header.
// `--check` fails when the file differs from what this would write now.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const source = readFileSync(join(root, 'src', 'extensions', 'host-context.ts'), 'utf8').replace(/\r\n/g, '\n');
const out = join(root, 'extension-types', 'mandalia-extension.d.ts');
const text = `// Generated from src/extensions/host-context.ts by \`npm run gen\`. Do not edit.
// Types for mandalia UI extensions: a custom element in an ES module, placed by the dashboard in a slot.
// Usage in a module:
//   import type { HostContext } from './mandalia-extension';
//   class MyPanel extends HTMLElement { host?: HostContext; connectedCallback() { ... } }
//   customElements.define('my-panel', MyPanel);

${source}`;

if (process.argv.includes('--check')) {
  if (!existsSync(out) || readFileSync(out, 'utf8') !== text) {
    console.error(`stale: ${out} (run: npm run gen)`);
    process.exit(1);
  }
} else {
  mkdirSync(dirname(out), { recursive: true });
  writeFileSync(out, text);
  console.log('wrote extension-types/mandalia-extension.d.ts');
}
