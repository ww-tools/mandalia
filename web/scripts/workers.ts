// How many browser tests run side by side (browser/playwright.config.ts): as many as the container really has
// processors and free memory for, since other work may be under way on the same computer, and never more than `MOST`.
export const MOST = 6;

// `process.availableMemory()` keeps to a memory limit the container was started with; `os.freemem()` does not.

/** What one worker takes with its browser and its mock kernel, measured, with room to spare. */
const FOR_EACH = 950 * 1024 * 1024;

/** Left free for everything else in the container and beside it. */
const SPARE = 1024 * 1024 * 1024;

/** `MANDALIA_BROWSER_WORKERS`, when set, is the number; otherwise it comes from what the container has. */
export function browserWorkers(env: Record<string, string | undefined>, processors: number, freeBytes: number = process.availableMemory()): number {
  const asked = env['MANDALIA_BROWSER_WORKERS'];
  if (asked !== undefined && asked !== '') {
    if (!/^[1-9][0-9]*$/.test(asked)) throw new Error(`MANDALIA_BROWSER_WORKERS must be a whole number from 1, not "${asked}"`);
    return Number(asked);
  }
  const byMemory = Math.floor((freeBytes - SPARE) / FOR_EACH);
  return Math.max(1, Math.min(MOST, Math.floor(processors / 2), byMemory));
}
