// Writes themes/expected/<id>.css and <id>.json: the golden output a Rust compiler must match.
// `--check` fails when a file differs from what src/theme/compile.ts produces now.
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse } from 'smol-toml';
import { compilePack } from '../src/theme/compile.ts';
import { listFiles, readText, readTextIfThere, someOf } from './read.ts';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const check = process.argv.includes('--check');
const dir = join(root, 'themes');
let stale = 0;
const write = (file, text) => {
  if (check) {
    if (readTextIfThere(file) !== text) {
      console.error(`stale: ${file} (run: npm run gen)`);
      stale++;
    }
  } else {
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, text);
  }
};
const packs = listFiles(dir, () => false).filter((n) => n.endsWith('.toml'));
for (const f of someOf(packs, 'theme pack', dir)) {
  const id = f.replace(/\.toml$/, '');
  const res = compilePack(parse(readText(join(dir, f))));
  if (!res.ok) {
    console.error(`${f} does not compile:`, JSON.stringify(res.problems));
    process.exit(1);
  }
  write(join(dir, 'expected', `${id}.css`), res.css);
  const json = { id, ok: true, checks: res.checks.map((c) => ({ fg: c.fg, bg: c.bg, role: c.role, required: c.required, ratio: c.ratio })) };
  write(join(dir, 'expected', `${id}.json`), JSON.stringify(json, null, 2) + '\n');
}
if (stale > 0) process.exit(1);
if (!check) console.log('wrote expected output');
