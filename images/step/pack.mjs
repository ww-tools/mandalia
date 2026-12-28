// A library as a package. Exit code 0: done; anything else says why on stderr.
//   node pack.mjs pack <work> <out> <folder> <version> <file>   runs the library's own code
//   node pack.mjs look <file> <folder> <name> <version>         reads the file, runs nothing of it
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gunzipSync } from "node:zlib";
import { fingerprint, isTest, secretIn } from "./secrets.mjs";

const [mode, ...args] = process.argv.slice(2);
const fail = (why) => {
  console.error(why);
  process.exit(1);
};
const json = (file) => JSON.parse(readFileSync(file, "utf8"));

if (mode === "pack") {
  const [work, out, folder, version, file] = args;
  const places = [work, join(work, folder)].filter((at) => existsSync(join(at, "package.json")));
  // The number is written into the files that are packed only, never into the product.
  for (const at of places) {
    const path = join(at, "package.json");
    writeFileSync(path, `${JSON.stringify({ ...json(path), version }, null, 2)}\n`);
  }
  const own = places.find((at) => json(join(at, "package.json")).scripts?.pack);
  const at = own ?? join(work, folder);
  const o = spawnSync("npm", own ? ["run", "pack"] : ["pack", "--ignore-scripts"], { cwd: at, stdio: ["ignore", "inherit", "inherit"] });
  if (o.status !== 0) fail("npm could not pack it.");
  const made = [at, work, join(work, folder)].map((d) => join(d, file)).find(existsSync);
  if (!made) fail(`Packing made no file named ${file}.`);
  copyFileSync(made, join(out, file));
} else if (mode === "look") {
  const [file, folder, name, version] = args;
  const tar = gunzipSync(readFileSync(file), { maxOutputLength: 2 ** 29 });
  const text = (from, to) => tar.toString("utf8", from, to).split("\0")[0];
  const found = new Map();
  let long = null;
  let described = null;
  for (let at = 0; at + 512 <= tar.length && tar[at]; ) {
    const size = Number.parseInt(text(at + 124, at + 136).trim() || "0", 8);
    if (!Number.isSafeInteger(size)) fail("The packed file cannot be read.");
    const type = String.fromCharCode(tar[at + 156]);
    const body = tar.subarray(at + 512, at + 512 + size);
    const prefix = text(at + 345, at + 500);
    const path = long ?? (prefix ? `${prefix}/${text(at, at + 100)}` : text(at, at + 100));
    at += 512 + Math.ceil(size / 512) * 512;
    // A long name comes in an entry of its own, before the file.
    if (type === "L") long = body.toString("utf8").split("\0")[0];
    else if (type === "x") long = /\d+ path=([^\n]*)\n/.exec(body.toString("utf8"))?.[1] ?? null;
    else {
      long = null;
      const inside = path.replace(/^[^/]+\//, "");
      if (inside === "package.json") described = JSON.parse(body.toString("utf8"));
      const binary = body.includes(0);
      // Named as in the product, so that what the person said of it there holds here too.
      const place = `${folder}/${inside}`;
      // Zero bytes are dropped, so that text saved in two bytes a letter is read too.
      for (const line of [inside, ...body.toString("utf8").replaceAll("\0", "").split(/\r?\n/)]) {
        const kind = secretIn(line, place, isTest(place), [folder]);
        // In a file that is not text, only what surely is a key counts.
        if (!kind || (binary && ["a password", "an email address"].includes(kind))) continue;
        const id = fingerprint(kind, place, line);
        found.set(id, { kind, file: secretIn(inside) ? "a file whose name holds it" : inside, id });
      }
    }
  }
  if (described?.name !== name || described?.version !== version) fail(`The packed file is not ${name} ${version}.`);
  console.log(JSON.stringify([...found.values()]));
} else fail("pack or look");
