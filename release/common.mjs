// What release/github.mjs and release/auto.mjs both need: the look for what must not become public,
// and the lock that lets only one run at a time. Also running a program within a time limit, for
// release/auto.mjs and tests/command.mjs. And the one way to web's packages, for tests/scenarios.mjs.
export { homes, secretIn } from '../images/step/secrets.mjs';
import { spawnSync } from 'node:child_process';
import { linkSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { uptime } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

// ---- a time limit --------------------------------------------------------------------------

const WITHIN = fileURLToPath(new URL('within.mjs', import.meta.url));

/** spawnSync, but when the time is over the program and everything it started are ended, and `late`
 *  is true. The program `--shell` with one argument runs that line in the system's shell. */
export function within(timeout, program, list, { stdio = ['pipe', 'pipe', 'pipe'], ...options } = {}) {
  // The longer limit here is only for a within.mjs that does not end itself.
  const o = spawnSync(process.execPath, [WITHIN, String(timeout), program, ...list], { maxBuffer: 2 ** 27, ...options, timeout: timeout + 180_000, stdio: [...stdio, 'pipe'] });
  return { ...o, late: String(o.output?.[3] ?? '') === 'late' || o.error?.code === 'ETIMEDOUT' };
}

// ---- web's packages -----------------------------------------------------------------------

/** The line that runs a program of Node among web's packages and gives what it prints. In a release those
 *  are only in the Docker volume, and their folder in web/ on the computer is missing or empty, so a container
 *  with the volume runs it, in /web. No second way for when they are on disk: a ticket's step would then
 *  try that one and not the release's. The program has ' and no ": cmd.exe runs the line in a release.
 *  `name` is the instance the container is counted to. */
export function amongPackages(name, program) {
  if (program.includes('"')) throw new Error(`a program for cmd.exe has ' and no ": ${program}`);
  return `docker run --rm --label mandalia.name=${name} -v mandalia-web-modules:/web/node_modules:ro -w /web node:26-trixie-slim node --input-type=module -e "${program}"`;
}

// ---- one run at a time ---------------------------------------------------------------------

function alive({ file }) {
  try {
    // Made before this computer started, its number may belong to another program by now.
    if (statSync(file).mtimeMs < Date.now() - uptime() * 1000 - 60_000) return false;
    process.kill(Number(readFileSync(file, 'utf8')), 0);
    return true;
  } catch (error) {
    return error.code === 'EPERM';
  }
}

/** Holds the lock until this program ends, or throws "busy" when another one holds it. */
export function lock(folder, name, busy) {
  // Numbered files: the next number can be made by only one, so a dead run's lock is never
  // removed from under a new one.
  const locks = () => readdirSync(folder).filter((f) => f.startsWith(name) && /^\d+$/.test(f.slice(name.length))).map((f) => ({ file: join(folder, f), n: Number(f.slice(name.length)) }));
  const mine = join(folder, `${name}new-${process.pid}`);
  writeFileSync(mine, String(process.pid));
  try {
    for (let i = 0; i < 5; i++) {
      const before = locks();
      if (before.some(alive)) throw busy;
      const file = join(folder, `${name}${Math.max(0, ...before.map((l) => l.n)) + 1}`);
      try {
        linkSync(mine, file);
      } catch (error) {
        if (error.code === 'EEXIST') continue;
        throw error;
      }
      process.on('exit', () => rmSync(file, { force: true }));
      if (locks().some((l) => l.file !== file && alive(l))) throw busy;
      for (const old of locks()) if (old.file !== file) rmSync(old.file, { force: true });
      return;
    }
    throw busy;
  } finally {
    rmSync(mine, { force: true });
  }
}

/** The key mandalia's own product has, and after it those it had, out of `mandalia status --json`.
 *  A commit or a ticket from before a change of key names an old one. None when there is no such product. */
export function ownKeys(status) {
  const own = status?.products?.find((p) => p.slug === 'mandalia' || p.old_slugs?.includes('mandalia'));
  return own ? [own.key, ...(own.old_keys ?? [])] : [];
}

/** The key and number a commit's title begins with, such as "PDF-12: …", when the key is one of these. */
export function titled(title, keys) {
  const found = /^([A-Z]+[0-9]*)-(\d+):/.exec(title);
  return found && keys.includes(found[1]) ? { name: `${found[1]}-${found[2]}`, number: found[2] } : null;
}
