// What a repository would send that must not leave: node scan.mjs REPO MAIN SINCE all|keys
// SINCE is what GitHub already has, or "-" for the whole history. With "keys" only keys count; with
// "all", for a public repository, also everything else secretIn knows. Prints what was found as
// JSON, naming the kind and the file, never the value: that is only in the fingerprint.
import { spawnSync } from "node:child_process";
import { fingerprint, isTest, KEYS, secretIn } from "./secrets.mjs";

const [repo, main, since, mode] = process.argv.slice(2);
const all = mode === "all";
const range = since === "-" ? [main] : [main, `^${since}`];

function git(args, input) {
  const o = spawnSync("git", ["-C", repo, "-c", "core.quotePath=false", ...args], { input, maxBuffer: Infinity, env: { ...process.env, GIT_NO_REPLACE_OBJECTS: "1" } });
  if (o.status !== 0) throw new Error(`git ${args[0]}: ${o.stderr ?? o.error}`);
  return o.stdout;
}

const found = new Map();
// The folders this product shares, or shared once, as a library.
const shared = [];
function look(text, file, binary = false) {
  const path = file ?? "";
  let inTest = isTest(path);
  for (const line of text.split(/\r?\n/)) {
    if (path.endsWith(".rs") && line.startsWith("#[cfg(test)]")) inTest = true;
    // In a file that is not text, only what surely is a key counts.
    const kind = all && !binary ? secretIn(line, path, inTest, shared) : KEYS.find(([, pattern]) => pattern.test(line))?.[0];
    if (!kind) continue;
    const id = fingerprint(kind, path, line);
    // A name that holds the value is not repeated.
    const shown = file === null ? null : secretIn(file) ? "a file whose name holds it" : file;
    found.set(id, { kind, file: shown, id });
  }
}

// The words that go with each change.
const format = all ? "%an <%ae>%n%cn <%ce>%n%B" : "%B";
look(git(["log", "--no-show-signature", `--format=${format}`, ...range, "--"]).toString("utf8"), null);

// Every file, and every name, that GitHub does not have yet.
const names = new Map();
for (const line of git(["rev-list", "--objects", ...range, "--"]).toString("utf8").split("\n")) {
  const at = line.indexOf(" ");
  if (at > 0 && line.length > at + 1) names.set(line.slice(0, at), line.slice(at + 1));
}
function* objects(ids) {
  for (let i = 0; i < ids.length; i += 500) {
    const out = git(["cat-file", "--batch"], `${ids.slice(i, i + 500).join("\n")}\n`);
    for (let at = 0; at < out.length; ) {
      const end = out.indexOf(10, at);
      const [id, type, size] = out.toString("utf8", at, end).split(" ");
      const body = out.subarray(end + 1, end + 1 + Number(size));
      at = end + 2 + Number(size);
      yield { file: names.get(id), type, text: body.toString("utf8") };
    }
  }
}
const ids = [...names.keys()];
for (const { text } of objects(ids.filter((id) => names.get(id) === "mandalia.json"))) {
  try {
    const folder = JSON.parse(text).shares;
    if (typeof folder === "string" && folder) shared.push(folder);
  } catch {
    // One that was broken once shared nothing.
  }
}
for (const { file, type, text } of objects(ids)) {
  look(file, file);
  // Zero bytes are dropped, so that text saved in two bytes a letter is read too.
  if (type === "blob") look(text.replaceAll("\0", ""), file, text.includes("\0"));
}
console.log(JSON.stringify([...found.values()]));
