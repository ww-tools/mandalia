// The one download for a new person: node release/setup.mjs <release folder> <zip file>
// It holds what is needed to start installing. The three large parts are not in it: the installers
// download them. No packages, since Git Bash on Windows has no program that makes a zip.
import { readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { crc32, deflateRawSync } from 'node:zlib';

const stop = (why) => { console.error(why); process.exit(1); };
const [folder, zip] = process.argv.slice(2);
if (!folder || !zip) stop('Use: node release/setup.mjs <release folder> <zip file>');
const { version } = JSON.parse(readFileSync(join(folder, 'release.json'), 'utf8'));

const within = (dir) => readdirSync(join(folder, dir), { withFileTypes: true })
  .flatMap((e) => (e.isDirectory() ? within(`${dir}/${e.name}`) : [`${dir}/${e.name}`]));
// The names come from install/, so that nothing else lying in the release folder goes along.
const installer = readdirSync(new URL('../install/', import.meta.url));
const names = ['release.json', ...installer, ...within('plugin')].filter((n) => !n.endsWith('.tar.gz')).sort();

const now = new Date();
const time = (now.getHours() << 11) | (now.getMinutes() << 5) | (now.getSeconds() >> 1);
const date = ((now.getFullYear() - 1980) << 9) | ((now.getMonth() + 1) << 5) | now.getDate();
const files = [], list = [];
let offset = 0;
for (const name of names) {
  let data, mode;
  try {
    data = readFileSync(join(folder, name));
    mode = statSync(join(folder, name)).mode;
  } catch {
    stop(`${name} is missing in ${folder}. Build the release again.`);
  }
  const packed = deflateRawSync(data, { level: 9 });
  const path = Buffer.from(`mandalia-${version}/${name}`);
  // What both headers say: version 2.0, names in UTF-8, deflated, time, checksum and sizes.
  const about = Buffer.alloc(26);
  [20, 0x800, 8, time, date].forEach((n, i) => about.writeUInt16LE(n, i * 2));
  [crc32(data), packed.length, data.length].forEach((n, i) => about.writeUInt32LE(n, 10 + i * 4));
  about.writeUInt16LE(path.length, 22);
  files.push(Buffer.from('PK\x03\x04'), about, path, packed);

  // "Made on Unix", so that a Mac keeps which files may be run.
  const entry = Buffer.alloc(46);
  entry.write('PK\x01\x02');
  entry.writeUInt16LE((3 << 8) | 20, 4);
  about.copy(entry, 6);
  entry.writeUInt32LE(((mode & 0o111 ? 0o100755 : 0o100644) << 16) >>> 0, 38);
  entry.writeUInt32LE(offset, 42);
  list.push(entry, path);
  offset += 30 + path.length + packed.length;
}
const directory = Buffer.concat(list);
const end = Buffer.alloc(22);
end.write('PK\x05\x06');
end.writeUInt16LE(names.length, 8);
end.writeUInt16LE(names.length, 10);
end.writeUInt32LE(directory.length, 12);
end.writeUInt32LE(offset, 16);
writeFileSync(zip, Buffer.concat([...files, directory, end]));
