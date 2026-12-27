// The version of a release: node release/version.mjs next [repair|new] [installed] | set X
// "next" prints the version after the present one, or after the installed one when that is given and
// higher: the middle number goes up, or with "repair" the last one. The first number only changes by
// "set". "set X" writes X wherever the version stands.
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

function next(kind, installed) {
  const other = installed === undefined ? now : numbers(installed) ?? stop(`The installed version, "${installed}", is not a version of three numbers, like 1.2.3.`);
  const [first, middle, last] = higher(other, now) ? other : now;
  console.log(kind === 'new' ? `${first}.${middle + 1n}.0` : `${first}.${middle}.${last + 1n}`);
}

const [command, version, installed] = process.argv.slice(2);
if (command === 'next' && ['new', 'repair'].includes(version ?? 'new')) next(version ?? 'new', installed);
else if (command === 'set') set(version);
else stop('Use: node release/version.mjs next [repair|new] [installed] | set X');
