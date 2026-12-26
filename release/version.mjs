// The version of a release: node release/version.mjs next | set X
// "next" prints the version after the present one, "set X" writes X wherever the version stands.
import { readFileSync, writeFileSync } from 'node:fs';

const at = (file) => new URL(`../${file}`, import.meta.url);
const read = (file) => readFileSync(at(file), 'utf8');
const stop = (why) => { console.error(why); process.exit(1); };
const numbers = (v) => /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.exec(v)?.slice(1).map(BigInt);
const higher = (a, b) => { const i = a.findIndex((n, k) => n !== b[k]); return i >= 0 && a[i] > b[i]; };

const inCargo = /(\[workspace\.package\][^[]*?^version = ")([^"]*)/m;
const present = inCargo.exec(read('Cargo.toml'))?.[2];
const now = numbers(present ?? '') ?? stop('Cargo.toml has no version of three numbers.');

function set(version) {
  const wanted = numbers(version ?? '') ?? stop(`"${version ?? ''}" is not a version of three numbers, like 1.2.3.`);
  if (!higher(wanted, now)) stop(`${version} is not higher than the present version, ${present}.`);
  // Every place is found before the first file is written, so a refusal changes nothing.
  const change = (file, places) => {
    let text = read(file);
    for (const place of places) {
      if (!place.test(text)) stop(`${file} has no version where one is expected.`);
      text = text.replace(place, (_, before) => before + version);
    }
    return [file, text];
  };
  const packages = ['app', 'domain', 'engine', 'store'];
  const files = [
    change('Cargo.toml', [inCargo]),
    change('Cargo.lock', packages.map((name) => new RegExp(`(^name = "${name}"\\r?\\nversion = ")[^"]*`, 'm'))),
    change('plugin/.claude-plugin/plugin.json', [/("version"\s*:\s*")[^"]*/]),
  ];
  for (const [file, text] of files) writeFileSync(at(file), text);
}

const [command, version] = process.argv.slice(2);
if (command === 'next') console.log(`${now[0]}.${now[1] + 1n}.0`);
else if (command === 'set') set(version);
else stop('Use: node release/version.mjs next | set X');
