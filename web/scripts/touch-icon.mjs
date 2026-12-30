// The pictures for a phone's home screen, drawn from the tab's own, the way the product template draws its one.
// Unlike there they are kept in public/: the image that builds mandalia has no browser. Run after changing icon.svg:
//   node scripts/touch-icon.mjs
import { readFileSync } from "node:fs";
import { chromium } from "@playwright/test";

const pages = new URL("../public/", import.meta.url);
const drawing = readFileSync(new URL("icon.svg", pages)).toString("base64");
const browser = await chromium.launch();
for (const size of [180, 192, 512]) {
  const page = await browser.newPage({ viewport: { width: size, height: size } });
  // On cream with a margin: a phone cuts the corners round and fills what is clear with black.
  const inner = Math.round((size * 148) / 180);
  await page.setContent(
    `<body style="margin:0;background:#fffaf4;display:grid;place-items:center;height:${size}px"><img width="${inner}" height="${inner}" src="data:image/svg+xml;base64,${drawing}">`,
  );
  await page.screenshot({ path: new URL(`icon-${size}.png`, pages).pathname });
  await page.close();
}
await browser.close();
