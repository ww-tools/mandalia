// Makes template/src/fonts/even-*.woff2, and in web/src/fonts the two Even Sans of mandalia's own pages: the digits of the Averia fonts, each on a cell as wide as the widest one.
// Averia has no tabular figures of its own, so font-variant-numeric alone changes nothing.
// Run after a new version of those fonts, once web/ has its packages: node tools/even-digits.mjs
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { brotliCompressSync, constants, inflateSync } from "node:zlib";

const root = new URL("../", import.meta.url);
const DIGITS = [..."0123456789"].map((d) => d.charCodeAt(0));
const u16 = (...values) => Buffer.from(values.flatMap((v) => [(v >> 8) & 255, v & 255]));
const u32 = (v) => Buffer.from([(v >>> 24) & 255, (v >>> 16) & 255, (v >>> 8) & 255, v & 255]);
const padded = (b) => Buffer.concat([b, Buffer.alloc(-b.length & 3)]);

/** The tables of a .woff file. */
function tables(file) {
  const found = {};
  for (let i = 0; i < file.readUInt16BE(12); i++) {
    const at = 44 + i * 20;
    const [from, packed, length] = [4, 8, 12].map((n) => file.readUInt32BE(at + n));
    const data = file.subarray(from, from + packed);
    found[file.toString("latin1", at, at + 4)] = packed < length ? inflateSync(data) : data;
  }
  return found;
}

/** Whose the font is, without the author's email address: nobody's address goes into a product or onto GitHub. */
const withoutAddress = (notice) => notice.replace(/ \([^()\s]+@[^()\s]+\)/g, "");

/** The glyph of a character, by the "format 4" table every browser reads. */
function glyphOf(cmap, char) {
  for (let i = 0; i < cmap.readUInt16BE(2); i++) {
    const t = cmap.subarray(cmap.readUInt32BE(8 + i * 8));
    if (t.readUInt16BE(0) !== 4) continue;
    const segments = t.readUInt16BE(6);
    for (let s = 0; s < segments; s += 2) {
      if (char > t.readUInt16BE(14 + s)) continue;
      const start = t.readUInt16BE(16 + segments + s);
      const delta = t.readUInt16BE(16 + 2 * segments + s);
      const at = 16 + 3 * segments + s;
      const range = t.readUInt16BE(at);
      if (char < start) break;
      if (!range) return (char + delta) & 0xffff;
      return (t.readUInt16BE(at + range + 2 * (char - start)) + delta) & 0xffff;
    }
  }
  throw new Error(`no glyph for ${String.fromCharCode(char)}`);
}

/** An outline moved sideways, without its hints. */
function moved(glyph, by) {
  const contours = glyph.readInt16BE(0);
  if (contours < 1) throw new Error("a digit made of other glyphs is not handled");
  const ends = glyph.subarray(10, 10 + contours * 2);
  const points = ends.readUInt16BE(ends.length - 2) + 1;
  let at = 10 + contours * 2;
  at += 2 + glyph.readUInt16BE(at);
  const flags = [];
  while (flags.length < points) {
    const flag = glyph[at++];
    const times = flag & 8 ? glyph[at++] + 1 : 1;
    for (let i = 0; i < times; i++) flags.push(flag);
  }
  const deltas = (short, same) =>
    flags.map((flag) => {
      if (flag & short) return glyph[at++] * (flag & same ? 1 : -1);
      if (flag & same) return 0;
      at += 2;
      return glyph.readInt16BE(at - 2);
    });
  const xs = deltas(2, 16);
  const ys = deltas(4, 32);
  xs[0] += by;
  const box = [2, 4, 6, 8].map((n) => glyph.readInt16BE(n));
  const head = u16(contours, box[0] + by, box[1], box[2] + by, box[3]);
  return padded(Buffer.concat([head, ends, u16(0), Buffer.from(flags.map((f) => f & 1)), u16(...xs), u16(...ys)]));
}

function names(entries) {
  const texts = entries.map(([, text]) => Buffer.from(text, "utf16le").swap16());
  let at = 0;
  const records = entries.map(([id], i) => {
    const record = u16(3, 1, 0x409, id, texts[i].length, at);
    at += texts[i].length;
    return record;
  });
  return Buffer.concat([u16(0, entries.length, 6 + 12 * entries.length), ...records, ...texts]);
}

function copyright(name) {
  for (let i = 0; i < name.readUInt16BE(2); i++) {
    const [platform, , , id, length, offset] = [0, 2, 4, 6, 8, 10].map((n) => name.readUInt16BE(6 + i * 12 + n));
    const from = name.readUInt16BE(4) + offset;
    if (platform === 3 && id === 0) return Buffer.from(name.subarray(from, from + length)).swap16().toString("utf16le");
  }
  throw new Error("the font does not say whose it is");
}

function evenDigits(file, family, style) {
  const font = tables(file);
  const long = font.head.readInt16BE(50) === 1;
  const loca = (n) => (long ? font.loca.readUInt32BE(n * 4) : font.loca.readUInt16BE(n * 2) * 2);
  const measured = font.hhea.readUInt16BE(34);
  const width = (n) => font.hmtx.readUInt16BE(Math.min(n, measured - 1) * 4);
  const old = DIGITS.map((char) => glyphOf(font.cmap, char));
  const cell = Math.max(...old.map(width));
  // Glyph 0, for what a font lacks, stays empty: the browser takes that from the next font.
  const glyphs = [
    Buffer.alloc(0),
    ...old.map((n) => moved(font.glyf.subarray(loca(n), loca(n + 1)), Math.round((cell - width(n)) / 2))),
  ];
  const starts = [0];
  for (const g of glyphs) starts.push(starts.at(-1) + g.length);
  const lefts = glyphs.map((g) => (g.length ? g.readInt16BE(2) : 0));
  const rights = glyphs.slice(1).map((g) => g.readInt16BE(6));

  const head = Buffer.from(font.head);
  head.writeUInt32BE(0, 8); // the checksum, filled in below
  head.writeUInt16BE(head.readUInt16BE(16) | 0x0800, 16); // "changed without loss", which WOFF2 asks for
  head.writeInt16BE(1, 50);
  const hhea = Buffer.from(font.hhea);
  hhea.writeUInt16BE(cell, 10);
  hhea.writeInt16BE(Math.min(...lefts.slice(1)), 12);
  hhea.writeInt16BE(cell - Math.max(...rights), 14);
  hhea.writeInt16BE(Math.max(...rights), 16);
  hhea.writeUInt16BE(glyphs.length, 34);
  const maxp = Buffer.from(font.maxp);
  maxp.writeUInt16BE(glyphs.length, 4);
  const os2 = Buffer.from(font["OS/2"]);
  os2.writeUInt16BE(DIGITS[0], 64);
  os2.writeUInt16BE(DIGITS[9], 66);
  const digits = u16(4, 32, 0, 4, 4, 1, 0, DIGITS[9], 0xffff, 0, DIGITS[0], 0xffff, 1 - DIGITS[0], 1, 0, 0);
  const made = {
    "OS/2": os2,
    cmap: Buffer.concat([u16(0, 1, 3, 1), u32(12), digits]),
    glyf: Buffer.concat(glyphs),
    head,
    hhea,
    hmtx: Buffer.concat(glyphs.map((_, i) => u16(cell, lefts[i]))),
    loca: Buffer.concat(starts.map(u32)),
    maxp,
    name: names([
      [0, withoutAddress(copyright(font.name))],
      [1, family],
      [2, style],
      [3, `${family} ${style}`],
      [4, `${family} ${style}`],
      [6, `${family.replace(" ", "")}-${style}`],
      [13, "SIL Open Font License, Version 1.1"],
      [14, "http://scripts.sil.org/OFL"],
    ]),
    post: Buffer.concat([u32(0x30000), font.post.subarray(4, 32)]),
  };
  return woff2(made);
}

const sum = (b) => {
  let total = 0;
  const whole = padded(b);
  for (let i = 0; i < whole.length; i += 4) total = (total + whole.readUInt32BE(i)) >>> 0;
  return total;
};

/** WOFF2 with every table as it is (glyf and loca marked "not transformed"). */
function woff2(made) {
  const tags = Object.keys(made);
  const known = ["cmap", "head", "hhea", "hmtx", "maxp", "name", "OS/2", "post", "cvt ", "fpgm", "glyf", "loca"];
  // The checksum of the whole font, as it is once unpacked.
  let from = 12 + 16 * tags.length;
  const directory = [Buffer.concat([u32(0x10000), u16(tags.length, 128, 3, tags.length * 16 - 128)])];
  for (const tag of tags) {
    directory.push(Buffer.from(tag), u32(sum(made[tag])), u32(from), u32(made[tag].length));
    from += padded(made[tag]).length;
  }
  const all = Buffer.concat([...directory, ...tags.map((tag) => padded(made[tag]))]);
  made.head.writeUInt32BE((0xb1b0afba - sum(all)) >>> 0, 8);

  const base128 = (n) => {
    const bytes = [n & 127];
    for (let rest = n >>> 7; rest; rest >>>= 7) bytes.unshift((rest & 127) | 128);
    return Buffer.from(bytes);
  };
  const entries = tags.map((tag) => {
    const plain = tag === "glyf" || tag === "loca" ? 3 << 6 : 0;
    return Buffer.concat([Buffer.from([known.indexOf(tag) | plain]), base128(made[tag].length)]);
  });
  const data = Buffer.concat(tags.map((tag) => made[tag]));
  const packed = brotliCompressSync(data, {
    params: { [constants.BROTLI_PARAM_MODE]: constants.BROTLI_MODE_FONT, [constants.BROTLI_PARAM_QUALITY]: 11 },
  });
  const list = Buffer.concat(entries);
  const head = Buffer.concat([
    Buffer.from("wOF2"),
    u32(0x10000),
    u32(0), // the length, filled in below
    u16(tags.length, 0),
    u32(all.length),
    u32(packed.length),
    u16(1, 0),
    Buffer.alloc(20),
  ]);
  // The whole file, too, ends on a multiple of four.
  const file = padded(Buffer.concat([head, list, packed]));
  file.writeUInt32BE(file.length, 8);
  return file;
}

// The engine image builds the pages from web/ alone, so they need files of their own.
const APP = "web/src/fonts/";
mkdirSync(new URL(APP, root), { recursive: true });
for (const kind of ["sans", "serif"]) {
  const from = new URL(`web/node_modules/@fontsource/averia-${kind}-libre/`, root);
  for (const [weight, style] of [
    [400, "Regular"],
    [700, "Bold"],
  ]) {
    const file = readFileSync(new URL(`files/averia-${kind}-libre-latin-${weight}-normal.woff`, from));
    // The licence keeps the name "Averia" for the unchanged fonts.
    const made = evenDigits(file, `Even ${kind === "sans" ? "Sans" : "Serif"}`, style);
    for (const folder of kind === "sans" ? ["template/src/fonts/", APP] : ["template/src/fonts/"]) {
      writeFileSync(new URL(`${folder}even-${kind}-${weight}.woff2`, root), made);
    }
  }
}
const licence = readFileSync(new URL("web/node_modules/@fontsource/averia-sans-libre/LICENSE", root), "utf8");
const notice = `Even Sans and Even Serif are the digits of Averia Sans Libre and Averia Serif Libre, set to one width.\nThe author's contact address is in the LICENSE of the @fontsource packages.\n\n${withoutAddress(licence)}`;
for (const folder of ["template/src/fonts/", APP]) writeFileSync(new URL(`${folder}LICENSE`, root), notice);
