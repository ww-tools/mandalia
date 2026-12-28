// The built page's files, each read once and kept. In a release web/dist is shared from Windows,
// where a read fails with ENOMEM while memory is short: that passes, so it is tried again.
import { readFile } from "node:fs/promises";
import { setTimeout as sleep } from "node:timers/promises";

/** How long to wait, in milliseconds, before each further try. */
const WAITS = [100, 300, 1000, 2000];

export function keeper(read: (file: URL) => Promise<Buffer> = readFile): (file: URL) => Promise<Buffer> {
  const kept = new Map<string, Buffer>();
  return async (file) => {
    const had = kept.get(file.href);
    if (had !== undefined) return had;
    for (let tries = 0; ; tries++) {
      try {
        const bytes = await read(file);
        kept.set(file.href, bytes);
        return bytes;
      } catch (error) {
        const wait = WAITS[tries];
        if (wait === undefined || (error as NodeJS.ErrnoException).code !== "ENOMEM") throw error;
        await sleep(wait);
      }
    }
  };
}
