// Reads `npm audit --json` on stdin. Fails on any advisory of moderate or higher
// severity whose id is not in the accepted list (argv[2..], from stack.toml).
// An advisory is named by its GitHub id (GHSA-...) or its npm number.
// An answer that is not the shape npm audit gives is a failure, never a pass: an empty
// object or a half-written answer must not read as "nothing found".
import { readFileSync } from "node:fs";

const accepted = new Set(process.argv.slice(2));
let report;
try {
  report = JSON.parse(readFileSync(0, "utf8"));
} catch {
  console.error("npm audit: the answer could not be read; the interface was not checked");
  process.exit(1);
}
if (report === null || typeof report !== "object" || Array.isArray(report)) {
  console.error("npm audit: the answer was not what npm audit gives; the interface was not checked");
  process.exit(1);
}
if (report.error) {
  console.error(`npm audit: ${report.error.summary ?? "it could not run"}; the interface was not checked`);
  process.exit(1);
}
const found = report.vulnerabilities;
if (found === null || typeof found !== "object" || Array.isArray(found)) {
  console.error("npm audit: the answer has no list of findings; the interface was not checked");
  process.exit(1);
}
// An audit of nothing (an empty lock file, the wrong folder) finds nothing.
if (!(report.metadata?.dependencies?.total > 0)) {
  console.error("npm audit: the answer covers no package; the interface was not checked");
  process.exit(1);
}
const failing = new Map();
for (const [name, v] of Object.entries(found)) {
  for (const via of v.via ?? []) {
    if (typeof via !== "object") continue;
    if (!["moderate", "high", "critical"].includes(via.severity)) continue;
    const ghsa = String(via.url ?? "").split("/").pop();
    const ids = [ghsa, String(via.source ?? "")];
    if (ids.some((id) => accepted.has(id))) continue;
    failing.set(ghsa || String(via.source), `${via.severity}: ${name} - ${via.title ?? "no title"}`);
  }
}
if (failing.size > 0) {
  for (const [id, text] of failing) console.error(`npm audit: ${id} ${text}`);
  process.exit(1);
}
console.log(`npm audit: no unaccepted advisory of moderate or higher (accepted: ${accepted.size})`);
