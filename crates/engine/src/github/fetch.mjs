// Puts GitHub's own program, one pinned version, into the volume. It is refused unless it is the file
// that the release's list of checksums names.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";

const [version] = process.argv.slice(1);
const arch = { x64: "amd64", arm64: "arm64" }[process.arch];
if (!arch) throw new Error(`There is no GitHub program for ${process.arch}.`);
const release = `https://github.com/cli/cli/releases/download/v${version}`;
const file = `gh_${version}_linux_${arch}.tar.gz`;

async function get(name) {
  const r = await fetch(`${release}/${name}`);
  if (!r.ok) throw new Error(`${name}: ${r.status}`);
  return Buffer.from(await r.arrayBuffer());
}

const list = (await get(`gh_${version}_checksums.txt`)).toString();
const wanted = list.split("\n").map((l) => l.trim().split(/\s+/)).find((l) => l[1] === file)?.[0];
const got = await get(file);
if (createHash("sha256").update(got).digest("hex") !== wanted) throw new Error(`${file} is not the file GitHub released.`);
writeFileSync(`/tmp/${file}`, got);
execFileSync("tar", ["-xzf", `/tmp/${file}`, "-C", "/tmp"]);
mkdirSync("/gh/bin", { recursive: true });
mkdirSync("/gh/config", { recursive: true });
copyFileSync(`/tmp/gh_${version}_linux_${arch}/bin/gh`, "/gh/bin/gh");
execFileSync("chown", ["-R", "1000:1000", "/gh"]);
writeFileSync("/gh/version", version);
