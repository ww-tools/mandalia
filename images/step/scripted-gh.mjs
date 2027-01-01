// Stands in for GitHub's program in tests, with its real wording. It signs in after two seconds, and
// later while a test keeps `hold` beside its settings folder. `orgs` there lists organizations, one a
// line. With `rejected` GitHub no longer takes the sign-in, and with `offline` it cannot be reached.
// Its repositories are bare ones on disk, in `github/<owner>/<name>.git`.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { basename, dirname } from "node:path";

const argv = process.argv.slice(2);
const args = argv.join(" ");
const config = process.env.GH_CONFIG_DIR;
const here = dirname(config);
const signedIn = `${config}/signed-in`;
const fail = (words) => {
  console.error(words);
  process.exit(1);
};
const missing = () => fail("gh: Not Found (HTTP 404)");

const at = (full) => `${here}/github/${full}.git`;
const about = (full) => `${at(full)}/stand-in.json`;
const read = (full) => ({ ...JSON.parse(readFileSync(about(full), "utf8")), full_name: full });
const repositories = () => {
  const root = `${here}/github`;
  if (!existsSync(root)) return [];
  return readdirSync(root).flatMap((owner) => readdirSync(`${root}/${owner}`).map((name) => `${owner}/${name.replace(/\.git$/, "")}`));
};
/** The value of `-f name=value` or `-F name=value`. */
const field = (name) => argv.find((a) => a.startsWith(`${name}=`))?.slice(name.length + 1);

/** The first commit GitHub makes on request: a README and nothing else. */
function readme(repo, text) {
  const git = (input, ...args) => execFileSync("git", ["-C", repo, "-c", "user.name=GitHub", "-c", "user.email=noreply@localhost", ...args], { input, encoding: "utf8" }).trim();
  const tree = git(`100644 blob ${git(text, "hash-object", "-w", "--stdin")}\tREADME.md\n`, "mktree");
  git("", "update-ref", "refs/heads/main", git("", "commit-tree", tree, "-m", "Initial commit"));
}

function make(owner) {
  const full = `${owner}/${field("name")}`;
  if (existsSync(at(full))) fail("gh: Repository creation failed: name already exists on this account (HTTP 422)");
  execFileSync("git", ["init", "-q", "--bare", "-b", "main", at(full)]);
  const made = { id: 1000 + repositories().length, private: field("private") === "true", description: field("description") ?? "", archived: false, actions: true };
  writeFileSync(about(full), JSON.stringify(made));
  if (field("auto_init") === "true") readme(at(full), `# ${field("name")}\n${made.description}\n`);
  console.log(JSON.stringify(read(full)));
}

/** With `no-rename` beside the settings, renaming fails. */
function rename(from, to) {
  if (existsSync(`${here}/no-rename`)) fail("gh: Server Error (HTTP 500)");
  if (existsSync(at(to))) fail("gh: Repository update failed: name already exists on this account (HTTP 422)");
  renameSync(at(from), at(to));
  return to;
}

/** A repository's releases, kept beside it. */
const listed = (full) => (existsSync(`${at(full)}/releases.json`) ? JSON.parse(readFileSync(`${at(full)}/releases.json`, "utf8")) : []);
const keep = (full, all) => writeFileSync(`${at(full)}/releases.json`, JSON.stringify(all));

function releases(full, method, [, id, asset]) {
  const all = listed(full);
  if (method === "POST") {
    all.push({ id: all.length + 1, tag_name: field("tag_name"), target: field("target_commitish"), draft: field("draft") === "true", assets: [] });
  } else if (method === "DELETE") {
    for (const r of all) r.assets = r.assets.filter((a) => String(a.id) !== asset);
  } else if (method === "PATCH") {
    all.find((r) => String(r.id) === id).draft = field("draft") === "true";
  }
  if (method !== "GET") keep(full, all);
  console.log(JSON.stringify(method === "POST" ? all.at(-1) : all.toReversed()));
}

/** `gh release upload TAG FILE --repo OWNER/NAME`. With `stops` beside the settings, it breaks off. */
function upload(tag, file, full) {
  const all = listed(full);
  const release = all.find((r) => r.tag_name === tag);
  if (!release) fail("release not found");
  const name = basename(file);
  if (release.assets.some((a) => a.name === name)) fail(`asset under the same name already exists: ${name}`);
  const stopped = existsSync(`${here}/stops`);
  const digest = `sha256:${createHash("sha256").update(readFileSync(file)).digest("hex")}`;
  release.assets.push({ id: Date.now() + release.assets.length, name, state: stopped ? "starter" : "uploaded", digest: stopped ? null : digest });
  keep(full, all);
  if (stopped) fail("error connecting to uploads.github.com");
}

function api() {
  const method = argv[1] === "-X" ? argv[2] : "GET";
  const path = argv[1] === "-X" ? argv[3] : argv[1];
  const [first, second, third, ...rest] = path.split("/");
  if (path === "user") console.log("test-person");
  else if (path === "user/orgs") process.stdout.write(existsSync(`${here}/orgs`) ? readFileSync(`${here}/orgs`, "utf8") : "");
  else if (method === "POST" && path === "user/repos") make("test-person");
  else if (method === "POST" && first === "orgs" && third === "repos") make(second);
  else if (first === "repositories") {
    const full = repositories().find((r) => String(read(r).id) === second);
    if (!full) missing();
    console.log(JSON.stringify(read(full)));
  } else if (first === "repos") {
    const full = `${second}/${third}`;
    if (!existsSync(at(full))) missing();
    if (rest.join("/") === "actions/permissions") writeFileSync(about(full), JSON.stringify({ ...read(full), actions: field("enabled") === "true" }));
    else if (rest[0]?.startsWith("releases")) releases(full, method, rest);
    else {
      if (method === "PATCH" && field("private")) writeFileSync(about(full), JSON.stringify({ ...read(full), private: field("private") === "true" }));
      console.log(JSON.stringify(read(method === "PATCH" && field("name") ? rename(full, `${second}/${field("name")}`) : full)));
    }
  } else missing();
}

if (args.startsWith("auth login")) {
  console.error("\n! First copy your one-time code: ABCD-1234\nOpen this URL to continue in your web browser: https://github.com/login/device");
  const wait = (ms) => new Promise((r) => setTimeout(r, ms));
  await wait(2000);
  for (let i = 0; i < 600 && existsSync(`${here}/hold`); i++) await wait(200);
  writeFileSync(signedIn, "");
  console.error("✓ Authentication complete.");
} else if (!existsSync(signedIn)) fail("You are not logged into any GitHub hosts. To log in, run: gh auth login");
else if (argv[0] === "api" && existsSync(`${here}/offline`)) fail("error connecting to api.github.com");
else if (argv[0] === "api" && existsSync(`${here}/rejected`)) fail("gh: Bad credentials (HTTP 401)");
else if (argv[0] === "api") api();
else if (argv[0] === "release" && argv[1] === "upload") upload(argv[2], argv[3], argv[5]);
