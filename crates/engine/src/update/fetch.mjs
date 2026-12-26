// Fetches a release: node -e <this> -- look|get BASE KEY INSECURE FOLDER [name:sha256...]
// "look" prints release.json when its signature is ours. "get" saves the named files into FOLDER,
// each only when it is what release.json says. Ends with 2 when the place cannot be reached and
// with 3 when what lies there is refused.
import { createHash, createPublicKey, verify } from "node:crypto";
import { createWriteStream } from "node:fs";
import { rename, rm } from "node:fs/promises";
import { join } from "node:path";

const [mode, base, key, insecure, folder, ...parts] = process.argv.slice(1);
const end = (code, why) => {
  process.stderr.write(why);
  process.exit(code);
};

// https only, also after redirects. Plain http is for tests.
async function open(name, seconds, missing = 2) {
  let at = new URL(name, base);
  const signal = AbortSignal.timeout(seconds * 1000);
  for (let hop = 0; hop < 6; hop++) {
    if (at.protocol !== "https:" && !(insecure === "1" && at.protocol === "http:")) end(3, "The address is not a safe one.");
    const r = await fetch(at, { redirect: "manual", signal });
    if (r.status >= 300 && r.status < 400 && r.headers.get("location")) at = new URL(r.headers.get("location"), at);
    else if (r.ok) return r.body;
    else end(r.status === 404 ? missing : 2, `${name}: ${r.status}`);
  }
  end(2, "Too many redirects.");
}

async function read(name, limit, missing) {
  const got = [];
  let size = 0;
  for await (const piece of await open(name, 30, missing)) {
    size += piece.length;
    if (size > limit) end(3, `${name} is too large.`);
    got.push(piece);
  }
  return Buffer.concat(got);
}

// GitHub takes no file over 2 GiB.
async function save(name, sha256) {
  const hash = createHash("sha256");
  const part = join(folder, `${name}.part`);
  const out = createWriteStream(part);
  let size = 0;
  try {
    for await (const piece of await open(name, 3600)) {
      size += piece.length;
      if (size > 2 ** 31) end(3, `${name} is too large.`);
      hash.update(piece);
      if (!out.write(piece)) await new Promise((go) => out.once("drain", go));
    }
    await new Promise((done, failed) => out.end((e) => (e ? failed(e) : done())));
    if (hash.digest("hex") !== sha256) {
      await rm(part, { force: true });
      end(3, `${name} is damaged.`);
    }
    await rename(part, join(folder, name));
  } catch (e) {
    await rm(part, { force: true });
    throw e;
  }
}

try {
  if (mode === "look") {
    const release = await read("release.json", 100_000);
    const signature = Buffer.from((await read("release.json.sig", 1000, 3)).toString().trim(), "base64");
    const ours = createPublicKey({ key: Buffer.from(key, "base64"), format: "der", type: "spki" });
    if (!verify(null, release, ours, signature)) end(3, "The signature is not ours.");
    process.stdout.write(release);
  } else {
    for (const part of parts) await save(...part.split(":"));
  }
} catch (e) {
  end(2, String(e.cause?.message ?? e.message));
}
