// Fails when a built page has no picture of its own for the browser tab. mandalia runs its own copy
// of this on every product with pages.
//   node tools/icon.mjs <folder with the built pages>
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve, sep } from "node:path";

// Shapes only mandalia's own mark has: the first of its leaves and of its petals.
const MARK = ["C27.5,-22.4 25.3,-57.6 5.5,-80.0", "C-21.2,-14.0 -48.8,-43.5 -36.0,-60.3"];

const pages = resolve(process.argv[2] ?? "dist");
// mandalia itself, which wears its mark.
const own = existsSync("release/auto.mjs");

/** The picture a link means, or why there is none. */
function picture(href, page) {
  if (href.startsWith("data:")) {
    const [kind, ...rest] = href.slice(5).split(",");
    const data = rest.join(",");
    if (!data) return { wrong: "is empty" };
    if (kind.endsWith(";base64")) return { bytes: Buffer.from(data, "base64") };
    try {
      return { bytes: Buffer.from(decodeURIComponent(data)) };
    } catch {
      return { bytes: Buffer.from(data) };
    }
  }
  if (!href) return { wrong: "is empty" };
  if (/^([a-z]+:|\/\/)/i.test(href)) return { wrong: `is not part of what is built (${href})` };
  const path = href.split(/[?#]/)[0];
  const file = resolve(path.startsWith("/") ? join(pages, path) : join(dirname(page), path));
  if (!file.startsWith(pages + sep) || !statSync(file, { throwIfNoEntry: false })?.isFile())
    return { wrong: `is missing from what is built (${href})` };
  const bytes = readFileSync(file);
  return bytes.length ? { bytes } : { wrong: `is empty (${href})` };
}

function judge(page) {
  const html = readFileSync(page, "utf8").replace(/<!--[\s\S]*?-->|(<script\b[^>]*>)[\s\S]*?<\/script>/gi, "$1");
  // A piece of a page has no tab.
  if (!/<!doctype|<html|<head/i.test(html)) return [];
  const links = [...html.matchAll(/<link\b((?:"[^"]*"|'[^']*'|[^'">])*)>/gi)].map(
    ([, inside]) =>
      new Map(
        [...inside.matchAll(/([^\s"'=<>/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+)))?/g)].map((a) => [
          a[1].toLowerCase(),
          a[2] ?? a[3] ?? a[4] ?? "",
        ]),
      ),
  );
  const rels = (link) => (link.get("rel") ?? "").toLowerCase().split(/\s+/);
  const wrong = links.some((link) => rels(link).includes("icon")) ? [] : ["has no picture for the browser tab"];
  for (const link of links.filter((l) => rels(l).some((r) => r === "icon" || r === "apple-touch-icon"))) {
    const found = picture((link.get("href") ?? "").trim(), page);
    if (found.wrong) wrong.push(`has a picture that ${found.wrong}`);
    else if (!own && MARK.some((shape) => found.bytes.includes(shape)))
      wrong.push("uses mandalia's own mark, which is for mandalia alone");
  }
  return wrong;
}

const found = existsSync(pages)
  ? readdirSync(pages, { recursive: true }).filter((f) => f.endsWith(".html") && !f.split(sep).includes("node_modules"))
  : [];
const wrong = found.flatMap((f) => judge(join(pages, f)).map((why) => `${f}: ${why}`));
if (wrong.length) {
  console.log(wrong.join("\n"));
  console.log(
    'Keep a drawing in public/icon.svg and name it in index.html: <link rel="icon" type="image/svg+xml" href="/icon.svg" />',
  );
  process.exitCode = 1;
}
