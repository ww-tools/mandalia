// Runs a library's finder, from the folder to look at: node finder.mjs <library>/design/drift.mjs
// Petal's finder, as released, takes only a packed file that lies in the product and calls any other
// name a mistake, also the release address mandalia writes. That one finding is dropped here.
// It also ends with a total and writes "exception file:line:" without the colon mandalia reads.
import { spawnSync } from "node:child_process";

const r = spawnSync(process.execPath, process.argv.slice(2), { encoding: "utf8", maxBuffer: 2 ** 27 });
const refused =
  /^package\.json:\d+: petal is named "https:\/\/github\.com\/[\w.-]+\/[\w.-]+\/releases\/download\/v[\w.-]+\/petal-[\w.-]+\.tgz", no packed file that is here\b/;
const lines = (r.stdout ?? "").split("\n");
const kept = lines.filter((line) => !refused.test(line));
const dropped = lines.length - kept.length;
// Its last line counts the findings. It is no finding itself.
let left;
const said = kept.flatMap((line) => {
  const total = /^(\d+) findings, \d+ exceptions\r?$/.exec(line);
  if (!total) return [line.replace(/^exception (?=.+?:\d+: )/, "exception: ")];
  left = total[1] - dropped;
  return [];
});
process.stdout.write(said.join("\n"));
process.stderr.write(r.stderr ?? String(r.error));
process.exitCode = dropped && r.status === 1 && left === 0 ? 0 : (r.status ?? 1);
