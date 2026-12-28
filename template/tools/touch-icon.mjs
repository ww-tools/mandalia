// The picture for a phone's home screen, drawn from the tab's own each time the pages are built, so
// that the two are always the same.
//   node tools/touch-icon.mjs <folder with the built pages>
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { chromium } from "@playwright/test";

const pages = process.argv[2] ?? "dist";
const drawing = readFileSync(join(pages, "icon.svg")).toString("base64");
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 180, height: 180 } });
// On cream with a margin: a phone cuts the corners round and fills what is clear with black.
await page.setContent(
  `<body style="margin:0;background:#fffaf4;display:grid;place-items:center;height:180px"><img width="148" height="148" src="data:image/svg+xml;base64,${drawing}">`,
);
await page.screenshot({ path: join(pages, "icon.png") });
await browser.close();
