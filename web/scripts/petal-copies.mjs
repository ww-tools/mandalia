// Fails when a copy of Petal lies in one of the folders given: node petal-copies.mjs <folder> ...
// Petal is had as the package "petal", at the address of a release. A copy is told by its colors and base
// styles side by side, or by its place.
import { readdirSync } from "node:fs";
import { basename, join } from "node:path";

const SKIPPED = new Set(["node_modules", "dist", "target", ".git", "shots", "test-results"]);

function copies(folder) {
  const entries = readdirSync(folder, { withFileTypes: true });
  const files = new Set(entries.filter((e) => e.isFile()).map((e) => e.name));
  if ((files.has("tokens.css") && files.has("base.css")) || (basename(folder) === "petal" && basename(join(folder, "..")) === "vendor")) return [folder];
  return entries.filter((e) => e.isDirectory() && !SKIPPED.has(e.name)).flatMap((e) => copies(join(folder, e.name)));
}

for (const found of process.argv.slice(2).flatMap(copies)) {
  console.log(`${found}: a copy of Petal. Use the package "petal" and remove it.`);
  process.exitCode = 1;
}
