// Stands in for GitHub's program in tests, with its real wording. It signs in after two seconds, and
// later while a test keeps `hold` beside its settings folder. `orgs` there lists organizations, one a
// line. With `rejected` GitHub no longer takes the sign-in, and with `offline` it cannot be reached.
// Its repositories are bare ones on disk, in `github/<owner>/<name>.git`.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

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

function make(owner) {
  const full = `${owner}/${field("name")}`;
  if (existsSync(at(full))) fail("gh: Repository creation failed: name already exists on this account (HTTP 422)");
  execFileSync("git", ["init", "-q", "--bare", "-b", "main", at(full)]);
  const made = { id: 1000 + repositories().length, private: field("private") === "true", description: field("description") ?? "", archived: false, actions: true };
  writeFileSync(about(full), JSON.stringify(made));
  console.log(JSON.stringify(read(full)));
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
    else console.log(JSON.stringify(read(full)));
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
