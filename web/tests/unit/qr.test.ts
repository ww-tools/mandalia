import { createHash } from "node:crypto";
import { expect, test } from "vitest";
import { qr } from "../../src/pages/settings/qr.ts";

test("the QR code of an address is the one a reader understands", () => {
  const rows = qr("https://mandalia.tail1234.ts.net") ?? [];
  // Read back by the jsQR decoder when this was written, as were all lengths up to 106 bytes.
  const picture = rows.map((row) => row.map(Number).join("")).join("");
  expect([rows.length, createHash("sha256").update(picture).digest("hex")]).toEqual([29, "8427b097cbea9ffa0d0f2009e0731596a83e073177c69582d3907707b595c8d0"]);
  expect(qr("x".repeat(107))).toBeNull();
});
