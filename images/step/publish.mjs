// Publishes a library's packed versions as releases of its repository, with GitHub's program gh.
//   node publish.mjs '<job>'          prints "sent <number>" for each, "said <why>" for the person, and
//       "found <json>" for what in the history the person can say is fine
//   node publish.mjs newest <known> a/b c/d
//       prints, as JSON, the number of each repository's latest release and GitHub's sha256 of its
//       packed files, keeping what was known
// The job: repo (the library's, here), id, main (what GitHub has of it), name, allowed (findings the
// person said are fine), versions (number, commit, file, sha256), gh (the program) and github (where
// repositories are). With `alone` (place, account) only the package becomes public: its releases go to
// a repository of its own, `id` once there is one, printed as "made <id> <owner/name>". The library's
// repository and history are not touched. Ends with 1 when GitHub did not do something: then it is
// tried again.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";

if (process.argv[2] === "newest") {
  // Without internet, what was found before stays.
  const found = JSON.parse(process.argv[3]);
  for (const repo of process.argv.slice(4)) {
    const r = await fetch(`https://api.github.com/repos/${repo}/releases/latest`, { headers: { "user-agent": "mandalia" } }).catch(() => null);
    const release = r?.ok ? await r.json() : null;
    const number = release && /^v?(\d+\.\d+\.\d+)$/.exec(release.tag_name)?.[1];
    if (!number) continue;
    const packed = release.assets.filter((a) => a.name.endsWith(".tgz") && /^sha256:[0-9a-f]{64}$/.test(a.digest));
    found[repo] = { number, files: Object.fromEntries(packed.map((a) => [a.name, a.digest.slice(7)])) };
  }
  console.log(JSON.stringify(found));
  process.exit(0);
}

const job = JSON.parse(process.argv[2]);
const say = (why) => console.log(`said ${why}`);

function run(program, args, env) {
  const o = spawnSync(program, args, { encoding: "utf8", maxBuffer: 2 ** 27, env: { ...process.env, ...env } });
  if (o.status !== 0) throw new Error(`${basename(program)} ${args[0]}: ${(o.stderr || String(o.error)).trim().slice(-300)}`);
  return o.stdout;
}
const [program, ...before] = job.gh;
const gh = (...args) => run(program, [...before, ...args]);
const api = (...args) => JSON.parse(gh("api", ...args) || "null");
const git = (...args) => run("git", ["-c", "core.hooksPath=/dev/null", "-c", "credential.helper=", "-c", `credential.helper=!${job.gh.join(" ")} auth git-credential`, "-C", job.repo, ...args]);
const within = (commit) => spawnSync("git", ["-C", job.repo, "merge-base", "--is-ancestor", commit, job.main]).status === 0;

/** Why the repository may not become public: everything there has to have been searched. */
function unsearched(full) {
  for (const line of git("ls-remote", `${job.github}${full}.git`).split("\n").filter(Boolean)) {
    const [commit, name] = line.split("\t");
    if (!(/^(HEAD$|refs\/heads\/main$|refs\/tags\/)/.test(name) && within(commit))) {
      return `Its repository holds ${name}, which mandalia did not put there and has not searched, so it was not made public.`;
    }
  }
  const scan = fileURLToPath(new URL("scan.mjs", import.meta.url));
  const found = JSON.parse(run(process.execPath, [scan, job.repo, job.main, "-", "all"], { HOME: "/nonexistent" }));
  const bad = found.filter((f) => !job.allowed.includes(f.id));
  if (bad.length === 0) return null;
  console.log(`found ${JSON.stringify(bad)}`);
  return `Its history has ${bad[0].kind} in ${bad[0].file ?? "the notes on its changes"}, so nothing was made public.`;
}

/** The package's own repository, made with nothing but a short README. Null when the name is taken. */
function own() {
  if (job.id) return api(`repositories/${job.id}`);
  const { place, account } = job.alone;
  const name = job.name.replace(/^@/, "").replaceAll("/", "-");
  // Also how one that was made just before a crash is known again.
  const description = `Releases of the package ${job.name}, made by mandalia. Each one holds the packed file.`;
  let there;
  try {
    there = api(`repos/${place}/${name}`);
  } catch (error) {
    if (!error.message.includes("HTTP 404")) throw error;
    const at = place === account ? "user/repos" : `orgs/${place}/repos`;
    return api("-X", "POST", at, "-f", `name=${name}`, "-f", `description=${description}`, "-F", "private=false", "-F", "auto_init=true");
  }
  if (there.description === description) return there;
  say(`${place}/${name} is there already and mandalia did not make it for this package, so nothing was published.`);
  return null;
}

/** Puts one version's files into its release. False when a file is there with other content. */
function publish(full, { number, commit, file, sha256 }, latest) {
  const tag = `v${number}`;
  const releases = `repos/${full}/releases`;
  const release =
    api(`${releases}?per_page=100`).find((r) => r.tag_name === tag) ??
    // A draft until both files are whole. Only the number goes with it: what tickets say was never searched.
    api("-X", "POST", releases, "-f", `tag_name=${tag}`, "-f", `target_commitish=${job.alone ? "main" : commit}`, "-f", `name=${number}`, "-f", `body=${job.name} ${number}`, "-F", "draft=true");
  const checksum = join(tmpdir(), `${basename(file)}.sha256`);
  const line = `${sha256}  ${basename(file)}\n`;
  writeFileSync(checksum, line);
  for (const path of [file, checksum]) {
    const digest = `sha256:${createHash("sha256").update(readFileSync(path)).digest("hex")}`;
    const there = release.assets.find((a) => a.name === basename(path));
    if (there?.state === "uploaded") {
      if (there.digest && there.digest !== digest) return false;
      continue;
    }
    // Left by an upload that stopped.
    if (there) gh("api", "-X", "DELETE", `${releases}/assets/${there.id}`);
    gh("release", "upload", tag, path, "--repo", full);
  }
  api("-X", "PATCH", `${releases}/${release.id}`, "-F", "draft=false", "-f", `make_latest=${latest}`);
  return true;
}

try {
  const there = job.alone ? own() : api(`repositories/${job.id}`);
  if (!there) process.exit(0);
  const { id, full_name: full, private: hidden } = there;
  if (job.alone) console.log(`made ${id} ${full}`);
  const why = hidden && !job.alone && unsearched(full);
  if (why) say(why);
  else {
    // Only after the files and, for the whole product, the history were searched.
    if (hidden) api("-X", "PATCH", `repos/${full}`, "-F", "private=false");
    job.versions.forEach((version, at) => {
      // One version that cannot go does not stop the ones after it.
      if (publish(full, version, at === job.versions.length - 1)) console.log(`sent ${version.number}`);
      else say(`${version.number} would get other content than it was given before, so it was not published.`);
    });
  }
} catch (error) {
  console.error(error.message);
  process.exit(1);
}
