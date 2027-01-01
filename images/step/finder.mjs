// Runs a library's finder, from the folder to look at: node finder.mjs <library>/design/drift.mjs
// Petal's finder, as released, ends with a total and writes "exception file:line:" without the colon
// mandalia reads.
import { spawnSync } from "node:child_process";

const r = spawnSync(process.execPath, process.argv.slice(2), { encoding: "utf8", maxBuffer: 2 ** 27 });
// Its last line counts the findings. It is no finding itself.
const said = (r.stdout ?? "").split("\n").flatMap((line) => (/^\d+ findings, \d+ exceptions\r?$/.test(line) ? [] : [line.replace(/^exception (?=.+?:\d+: )/, "exception: ")]));
process.stdout.write(said.join("\n"));
process.stderr.write(r.stderr ?? String(r.error));
process.exitCode = r.status ?? 1;
