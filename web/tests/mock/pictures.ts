// Small PNG pictures that look like screens of a product, drawn here so that no file or package is needed.
import { crc32, deflateSync } from "node:zlib";

const WIDTH = 640;
const HEIGHT = 440;
type Color = [number, number, number];
/** left, top, width, height, color */
type Box = [number, number, number, number, Color];

const PAPER: Color = [255, 255, 255];
const DESK: Color = [232, 228, 222];
const DARK: Color = [60, 52, 48];
const LINE: Color = [176, 170, 164];
const BUTTON: Color = [200, 74, 112];

/** A window with a title bar and a button, and a page of written lines. */
function screen(marks: Box[]): Box[] {
  const lines = Array.from({ length: 11 }, (_, i): Box => [200, 100 + i * 24, i % 4 === 3 ? 150 : 240, 8, LINE]);
  return [
    [0, 0, WIDTH, HEIGHT, DESK],
    [0, 0, WIDTH, 48, DARK],
    [20, 18, 140, 12, PAPER],
    [520, 10, 100, 28, BUTTON],
    [170, 68, 300, 356, PAPER],
    ...lines,
    ...marks,
  ];
}

const SCREENS: Record<string, Box[]> = {
  "/api/v1/attachments/2": screen([[316, 392, 8, 18, DARK]]),
  "/api/v1/attachments/3": screen([
    [420, 392, 8, 18, DARK],
    [434, 392, 16, 18, DARK],
  ]),
};

function chunk(kind: string, data: Buffer): Buffer {
  const body = Buffer.concat([Buffer.from(kind), data]);
  const sized = Buffer.alloc(4);
  sized.writeUInt32BE(data.length);
  const sum = Buffer.alloc(4);
  sum.writeUInt32BE(crc32(body));
  return Buffer.concat([sized, body, sum]);
}

export function picture(path: string): Buffer | null {
  const boxes = SCREENS[path];
  if (boxes === undefined) return null;
  // Every row starts with the byte that says it is not filtered.
  const rows = Buffer.alloc(HEIGHT * (1 + WIDTH * 3));
  for (const [left, top, width, height, color] of boxes)
    for (let y = top; y < top + height; y++) for (let x = left; x < left + width; x++) rows.set(color, y * (1 + WIDTH * 3) + 1 + x * 3);
  const head = Buffer.alloc(13);
  head.writeUInt32BE(WIDTH, 0);
  head.writeUInt32BE(HEIGHT, 4);
  head.set([8, 2], 8);
  return Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), chunk("IHDR", head), chunk("IDAT", deflateSync(rows)), chunk("IEND", Buffer.alloc(0))]);
}
