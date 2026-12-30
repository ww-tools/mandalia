// A QR code for a short address: bytes, medium error correction, sizes 1 to 6, the first mask.
// Up to size 6 all blocks are equally long and no size is written into the picture.

/** For each size: check bytes in a block, blocks, bytes in all. */
const SIZES = [
  [10, 1, 26],
  [16, 1, 44],
  [26, 1, 70],
  [18, 2, 100],
  [24, 2, 134],
  [16, 4, 172],
] as const;

/** Level M and mask 0, with their own check bits. */
const FORMAT = 0x5412;

/** A product in the field of 256 that QR codes count in. */
function times(a: number, b: number): number {
  let out = 0;
  for (let i = 7; i >= 0; i--) out = ((out << 1) ^ ((out >>> 7) * 0x11d) ^ (((b >>> i) & 1) * a)) & 0xff;
  return out;
}

/** The Reed-Solomon check bytes of one block. */
function check(data: number[], length: number): number[] {
  const divisor = [...Array<number>(length - 1).fill(0), 1];
  let root = 1;
  for (let i = 0; i < length; i++) {
    for (let j = 0; j < length; j++) divisor[j] = times(divisor[j] ?? 0, root) ^ (divisor[j + 1] ?? 0);
    root = times(root, 2);
  }
  const rest = Array<number>(length).fill(0);
  for (const byte of data) {
    const factor = byte ^ (rest.shift() ?? 0);
    rest.push(0);
    for (let i = 0; i < length; i++) rest[i] = (rest[i] ?? 0) ^ times(divisor[i] ?? 0, factor);
  }
  return rest;
}

/** The bytes as they go into the picture: the blocks' data in turns, then their check bytes. */
function codewords(bytes: Uint8Array, [each, blocks, all]: (typeof SIZES)[number]): number[] {
  const room = all - each * blocks;
  // Four bits of kind, eight of length, the bytes, then nothing up to a whole byte.
  const bits = [0x40 | (bytes.length >> 4)];
  let carry = bytes.length & 15;
  for (const b of bytes) {
    bits.push((carry << 4) | (b >> 4));
    carry = b & 15;
  }
  bits.push(carry << 4);
  while (bits.length < room) bits.push((bits.length - bytes.length) % 2 === 0 ? 0xec : 0x11);
  const size = room / blocks;
  const data = Array.from({ length: blocks }, (_, i) => bits.slice(i * size, (i + 1) * size));
  const checks = data.map((block) => check(block, each));
  const inTurns = (parts: number[][]): number[] => Array.from({ length: parts[0]?.length ?? 0 }, (_, i) => parts.map((p) => p[i] ?? 0)).flat();
  return [...inTurns(data), ...inTurns(checks)];
}

/** Rows of dark and light squares, or null for a text too long for these sizes. */
export function qr(text: string): boolean[][] | null {
  const bytes = new TextEncoder().encode(text);
  const at = SIZES.findIndex(([each, blocks, all]) => bytes.length <= all - each * blocks - 2);
  const spec = SIZES[at];
  if (spec === undefined) return null;
  const n = 21 + 4 * at;
  const dark = Array.from({ length: n }, () => Array<boolean>(n).fill(false));
  const fixed = Array.from({ length: n }, () => Array<boolean>(n).fill(false));
  const set = (x: number, y: number, on: boolean): void => {
    const row = dark[y];
    const taken = fixed[y];
    if (row === undefined || taken === undefined || x < 0 || x >= n) return;
    row[x] = on;
    taken[x] = true;
  };
  /** Rings around a middle; `light` says which distances stay white. */
  const rings = (cx: number, cy: number, r: number, light: number[]): void => {
    for (let dy = -r; dy <= r; dy++) for (let dx = -r; dx <= r; dx++) set(cx + dx, cy + dy, !light.includes(Math.max(Math.abs(dx), Math.abs(dy))));
  };
  for (let i = 0; i < n; i++) {
    set(6, i, i % 2 === 0);
    set(i, 6, i % 2 === 0);
  }
  rings(3, 3, 4, [2, 4]);
  rings(n - 4, 3, 4, [2, 4]);
  rings(3, n - 4, 4, [2, 4]);
  if (at > 0) rings(n - 7, n - 7, 2, [1]);
  const bit = (i: number): boolean => ((FORMAT >> i) & 1) === 1;
  for (let i = 0; i < 6; i++) {
    set(8, i, bit(i));
    set(5 - i, 8, bit(9 + i));
  }
  set(8, 7, bit(6));
  set(8, 8, bit(7));
  set(7, 8, bit(8));
  for (let i = 0; i < 8; i++) set(n - 1 - i, 8, bit(i));
  for (let i = 8; i < 15; i++) set(8, n - 15 + i, bit(i));
  set(8, n - 8, true);

  const words = codewords(bytes, spec);
  let next = 0;
  // Two columns at a time from the right, up and down in turns, past the upright line of dashes.
  for (let right = n - 1; right > 0; right -= 2) {
    if (right === 6) right = 5;
    const up = ((right + 1) & 2) === 0;
    for (let step = 0; step < n; step++) {
      const y = up ? n - 1 - step : step;
      for (const x of [right, right - 1]) {
        if (fixed[y]?.[x] !== false) continue;
        const on = (((words[next >> 3] ?? 0) >> (7 - (next & 7))) & 1) === 1;
        const row = dark[y];
        if (row) row[x] = on !== ((x + y) % 2 === 0);
        next++;
      }
    }
  }
  return dark;
}
