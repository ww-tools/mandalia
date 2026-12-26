// Fails when a color is written anywhere but in the theme file.
import { globSync, readFileSync } from "node:fs";

const COLOR =
  /#[0-9a-f]{3,8}\b(?![\w-])|\b(?:rgba?|hsla?|oklch|oklab|lab|lch)\(|\b(?:linear|radial|conic)-gradient\(|\bbox-shadow\s*:|:\s*(?:white|black|red|gray|grey|pink)\b/i;
let bad = 0;
for (const file of globSync("src/**/*.{css,ts,tsx}")) {
  const path = file.replaceAll("\\", "/");
  if (path === "src/theme/colors.css" || path === "src/mark/peony.ts") continue;
  readFileSync(file, "utf8")
    .split("\n")
    .forEach((line, i) => {
      if (!COLOR.test(line)) return;
      bad += 1;
      console.error(`${path}:${i + 1}: ${line.trim()}`);
    });
}
if (bad > 0) {
  console.error(`${bad} literal colors, gradients or shadows. Use the names in src/theme/colors.css.`);
  process.exit(1);
}
