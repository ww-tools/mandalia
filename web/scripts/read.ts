// Every read the checks of the interface make goes through here, so that "could not look" is never mistaken for
// "nothing there". A read that fails for a passing reason (a folder shared into a container answers "Cannot allocate
// memory" now and then) is tried again; every other failure is thrown, and Node's message names the path. Only
// `readTextIfThere` accepts "not found", and only that.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';

const TRIES = 5;
const PASSING: readonly unknown[] = ['ENOMEM', 'EINTR', 'EAGAIN', 'EWOULDBLOCK'];

const codeOf = (error: unknown): unknown => (error as { code?: unknown } | null)?.code;

/** `read`, again after a short wait when it failed for a passing reason. */
export function retried<T>(read: () => T): T {
  for (let tried = 1; ; tried += 1) {
    try {
      return read();
    } catch (error) {
      if (tried >= TRIES || !PASSING.includes(codeOf(error))) throw error;
      Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, tried * 50);
    }
  }
}

export const readText = (path: string): string => retried(() => readFileSync(path, 'utf8'));

/** The text of a file that is allowed to be missing, or null when nothing is there. */
export function readTextIfThere(path: string): string | null {
  try {
    return readText(path);
  } catch (error) {
    if (codeOf(error) === 'ENOENT') return null;
    throw error;
  }
}

/** A check that found nothing to look at has not checked anything: the wrong or an empty folder. */
export function someOf<T>(found: T[], what: string, where: string): T[] {
  if (found.length === 0) throw new Error(`${where}: no ${what} found, so nothing was checked`);
  return found;
}

/**
 * Every file below `root`, as sorted paths from it with `/` separators; `enter` says which folders to read. A folder
 * or link that cannot be looked at throws, and so does a tree with no file at all.
 */
export function listFiles(root: string, enter: (path: string, name: string) => boolean = () => true): string[] {
  const out: string[] = [];
  const walk = (dir: string): void => {
    for (const entry of retried(() => readdirSync(join(root, dir), { withFileTypes: true }))) {
      const path = dir === '' ? entry.name : `${dir}/${entry.name}`;
      // A link that leads nowhere is something that could not be looked at.
      const isDir = entry.isSymbolicLink() ? retried(() => statSync(join(root, path))).isDirectory() : entry.isDirectory();
      if (!isDir) out.push(path);
      else if (enter(path, entry.name)) walk(path);
    }
  };
  walk('');
  return someOf(out.sort(), 'file', root);
}
