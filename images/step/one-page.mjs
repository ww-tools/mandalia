// Makes the finished pages of a product into one page that needs no other file, for a Claude
// artifact. Prints the page. What does not fit is said in plain words and nothing is printed.
// What HTML and CSS load is certain, and is refused here when it does not fit. What the script loads
// is not: names of files are put in where they stand, and open-page.mjs opens the page to see the rest.
//   node one-page.mjs <folder with the pages> <title>
import { readdirSync, readFileSync } from "node:fs";
import { join, posix, relative, sep } from "node:path";
import { makeWhole } from "./page-script.mjs";

const LIMIT = 16 * 1024 * 1024;
const TYPES = {
  png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp", avif: "image/avif", svg: "image/svg+xml", ico: "image/x-icon",
  woff: "font/woff", woff2: "font/woff2", ttf: "font/ttf", otf: "font/otf", mp3: "audio/mpeg", wav: "audio/wav", ogg: "audio/ogg", mp4: "video/mp4", webm: "video/webm",
};

const DRAWING = "The page takes a drawing out of another picture file (use href), which a browser does not do inside one page. Put the drawing into the page itself.";

class Unfit extends Error {}
const unfit = (why) => {
  throw new Unfit(why);
};

const [root, title = ""] = process.argv.slice(2);
const files = new Set(
  readdirSync(root, { recursive: true, withFileTypes: true })
    .filter((e) => e.isFile())
    .map((e) => relative(root, join(e.parentPath, e.name)).split(sep).join("/")),
);
const text = (file) => readFileSync(join(root, file), "utf8");
const extension = (file) => posix.extname(file).slice(1).toLowerCase();
const elsewhere = (ref) => /^(https?:)?\/\//i.test(ref);
const inside = (ref) => /^(data:|blob:|#|mailto:|$)/i.test(ref);

/** The file a reference in `from` means. It must be there. */
function find(ref, from) {
  if (elsewhere(ref)) unfit(`The page loads something from elsewhere (${ref.slice(0, 80)}), which an artifact cannot do.`);
  let path = ref.split(/[?#]/)[0];
  try {
    path = decodeURIComponent(path);
  } catch {}
  const file = posix.normalize(path.startsWith("/") ? path.slice(1) : posix.join(posix.dirname(from), path));
  if (!files.has(file)) unfit(`A file the page needs is missing: ${ref.slice(0, 120)}`);
  return file;
}

function dataUrl(file) {
  return `data:${TYPES[extension(file)] ?? "application/octet-stream"};base64,${readFileSync(join(root, file)).toString("base64")}`;
}

const carry = (ref, from) => (inside(ref) ? ref : dataUrl(find(ref, from)));

function style(css, from) {
  const whole = css.replace(/@import\s+(?:url\(\s*)?["']?([^"');\s]+)["']?\s*\)?([^;]*);/g, (_, ref, media) => {
    const file = find(ref, from);
    const taken = style(text(file), file);
    return media.trim() ? `@media ${media.trim()}{${taken}}` : taken;
  });
  return whole.replace(/url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s"']+))\s*\)/g, (all, a, b, c) => {
    const ref = a ?? b ?? c;
    return inside(ref) ? all : `url("${dataUrl(find(ref, from))}")`;
  });
}

/** The file a script means, if there is one: from the root of the pages or from its own folder. */
function lookup(ref, from) {
  let path = ref.split(/[?#]/)[0];
  try {
    path = decodeURIComponent(path);
  } catch {}
  // A lone word is not taken for a file that has no ending.
  if (!path.includes("/") && !extension(path)) return;
  const near = path.startsWith("/") ? [path.slice(1)] : [posix.join(posix.dirname(from), path), path];
  return near.map((f) => posix.normalize(f)).find((f) => files.has(f) && f !== from);
}

function script(code, from) {
  const out = makeWhole(code, from, { types: TYPES, lookup, dataUrl, unfit, elsewhere, inside });
  return out.replace(/<\/script/gi, "<\\/script").replace(/<!--/g, "\\x3C!--");
}

const attributes = (s) => new Map([...s.matchAll(/([^\s"'=<>/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+)))?/g)].map((m) => [m[1].toLowerCase(), m[2] ?? m[3] ?? m[4] ?? ""]));
const tag = (name, attrs) => `<${name}${[...attrs].map(([k, v]) => (v === "" ? ` ${k}` : ` ${k}="${v.replaceAll('"', "&quot;")}"`)).join("")}>`;

function page() {
  if (!files.has("index.html")) unfit("The finished pages have no index.html.");
  const later = [];
  const whole = text("index.html").replace(
    /<!--[\s\S]*?-->|<(script|style)\b([^>]*)>([\s\S]*?)<\/\1\s*>|<([a-z][\w-]*)\b((?:"[^"]*"|'[^']*'|[^'">])*?)\/?>/gi,
    (all, block, blockAttrs, body, name, attrs) => {
      if (block?.toLowerCase() === "style") return `<style${blockAttrs}>${style(body, "index.html")}</style>`;
      if (block) {
        const a = attributes(blockAttrs);
        const src = a.get("src");
        const type = (a.get("type") ?? "").toLowerCase();
        if (!["", "module", "text/javascript"].includes(type)) return all;
        const file = src === undefined ? "index.html" : find(src, "index.html");
        const code = script(src === undefined ? body : text(file), file);
        const defer = a.has("defer") && type !== "module";
        for (const k of ["src", "crossorigin", "integrity", "defer", "async"]) a.delete(k);
        const made = `${tag("script", a)}${code}</script>`;
        // A script written into the page runs where it stands, so one that waited goes to the end.
        if (!defer) return made;
        later.push(made);
        return "";
      }
      if (!name) return all;
      const a = attributes(attrs);
      const element = name.toLowerCase();
      if (element === "link") {
        const rel = (a.get("rel") ?? "").toLowerCase();
        const href = a.get("href") ?? "";
        if (rel === "stylesheet") return `<style>${style(text(find(href, "index.html")), find(href, "index.html")).replace(/<\/style/gi, "<\\/style")}</style>`; // petal: the product's own style, carried into its one page
        if (rel.includes("icon")) return tag(name, a.set("href", carry(href, "index.html")));
        // Hints and the like: there is nothing left to fetch ahead.
        return /preload|prefetch|preconnect|manifest/.test(rel) ? "" : all;
      }
      if (element === "use" && !inside(a.get("href") ?? a.get("xlink:href") ?? "")) unfit(DRAWING);
      let changed = false;
      for (const k of ["src", "poster", "srcset", "style", ...(element === "image" || element === "use" ? ["href", "xlink:href"] : [])]) {
        const v = a.get(k);
        if (v === undefined) continue;
        let now = v;
        if (k === "style") now = style(v.replaceAll("&quot;", '"'), "index.html");
        else if (k === "srcset" && !v.includes("data:")) now = v.split(",").map((one) => one.trim().replace(/^\S+/, (ref) => carry(ref, "index.html"))).join(", ");
        else if (k !== "srcset") now = carry(v, "index.html");
        changed ||= now !== v;
        a.set(k, now);
      }
      return changed ? tag(name, a) : all;
    },
  );
  const name = `<title>${title.replaceAll("&", "&amp;").replaceAll("<", "&lt;")}</title>`;
  let out = /<title>[\s\S]*?<\/title>/i.test(whole) ? whole.replace(/<title>[\s\S]*?<\/title>/i, () => name) : whole.replace(/<head[^>]*>|^/i, (head) => head + name);
  if (later.length) out = out.includes("</body>") ? out.replace(/<\/body>(?![\s\S]*<\/body>)/, () => `${later.join("")}</body>`) : out + later.join("");
  if (Buffer.byteLength(out) > LIMIT) unfit("The page is larger than the 16 MB an artifact may be. Smaller pictures would help.");
  return out;
}

try {
  process.stdout.write(page());
} catch (e) {
  if (!(e instanceof Unfit)) throw e;
  console.error(e.message);
  process.exitCode = 2;
}
