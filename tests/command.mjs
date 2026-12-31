// The commands of tests/scenarios.mjs.
import { within } from "../release/common.mjs";

/** Runs a line in the system's shell and gives what it printed. One that fails or never ends throws, so
 *  that it fails its scenario and the others go on. Nothing of it is left then: a docker.exe that runs
 *  on would hold the folder it was started in, and no release could be built there. */
export function command(line, { timeout = 300_000, ...options } = {}) {
  const o = within(timeout, "--shell", [line], { encoding: "utf8", ...options });
  if (o.late) throw new Error(`no end after ${timeout / 1000} s: ${line.slice(0, 200)}`);
  if (o.error) throw o.error;
  // What it says on the side goes into the error, not into the output: much of it is expected.
  if (o.status !== 0) throw new Error(`Command failed: ${line}\n${o.stderr}`);
  return o.stdout;
}
