// @vitest-environment node
// biome-ignore-all lint/suspicious/noTemplateCurlyInString: these are pieces of a built script
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { afterAll, expect, test } from "vitest";

const tool = join(import.meta.dirname, "../../../images/step/one-page.mjs");
const made: string[] = [];
afterAll(() => {
  for (const d of made) rmSync(d, { recursive: true, force: true });
});

function pages(files: Record<string, string>): string {
  const root = mkdtempSync(join(tmpdir(), "one-page-"));
  made.push(root);
  for (const [name, content] of Object.entries(files)) {
    mkdirSync(dirname(join(root, name)), { recursive: true });
    writeFileSync(join(root, name), content);
  }
  return root;
}

const html = `<!doctype html><html><head><meta charset="utf-8" /><title>x</title>
<link rel="icon" href="/dot.svg" />
<script type="module" crossorigin src="/assets/app.js"></script>
<link rel="stylesheet" crossorigin href="/assets/app.css">
</head><body><div id="root"></div><img src="/dot.svg" alt="a dot"></body></html>`;
const good = {
  "index.html": html,
  "assets/app.js": 'const end="</script>",pic="/assets/pic.png";document.title=end+pic;',
  "assets/app.css": '@font-face{font-family:a;src:url(./font.woff2)}body{background:url("/assets/pic.png")}',
  "assets/pic.png": "png",
  "assets/font.woff2": "font",
  "dot.svg": "<svg/>",
};

test("the_finished_pages_become_one_page", () => {
  const out = execFileSync(process.execPath, [tool, pages(good), "Bread & <Butter>"], { encoding: "utf8" });
  expect(out).toContain('<script type="module">');
  expect(out).toContain('end="<\\/script>"');
  expect(out).toContain(`pic="data:image/png;base64,${btoa("png")}"`);
  expect(out).toContain(`url("data:font/woff2;base64,${btoa("font")}")`);
  expect(out).toContain(`url("data:image/png;base64,${btoa("png")}")`);
  expect(out).toContain(`src="data:image/svg+xml;base64,${btoa("<svg/>")}"`);
  expect(out).toContain("<title>Bread &amp; &lt;Butter></title>");
  expect(out).not.toMatch(/(src|href)="\/|url\(\.?\/|"\/assets/);

  const refused = (change: Record<string, string>) => {
    const run = spawnSync(process.execPath, [tool, pages({ ...good, ...change }), "x"], { encoding: "utf8" });
    expect([run.status, run.stdout]).toEqual([2, ""]);
    return run.stderr;
  };
  expect(refused({ "assets/app.css": "body{background:url(/assets/gone.png)}" })).toContain("missing: /assets/gone.png");
  expect(refused({ "index.html": html.replace("/dot.svg", "https://example.com/a.png") })).toContain("from elsewhere");
  expect(refused({ "index.html": html.replace("</body>", '<svg><use href="/dot.svg#a"/></svg></body>') })).toContain("drawing out of another");

  // The only thing refused in a script: one that is not in one file, or cannot be read.
  const says = (code: string, why: string, more: Record<string, string> = {}) => expect(refused({ "assets/app.js": code, ...more }), code).toContain(why);
  for (const code of ['import("./more.js")', "import(`./more.js`)", 'import{a}from"./more.js";a()', 'export*from"./more.js"', 'export{a}from"./more.js"'])
    says(code, "split into several files", { "assets/more.js": "export const a=()=>1" });
  says("const = ;", "could not be read");

  const fits = (code: string, more: Record<string, string> = {}) =>
    execFileSync(process.execPath, [tool, pages({ ...good, "assets/app.js": code, ...more }), "x"], { encoding: "utf8" });
  const png = `data:image/png;base64,${btoa("png")}`;
  const svg = `data:image/svg+xml;base64,${btoa("<svg/>")}`;
  // A name is put in however a real build writes it: from the root, from the script's folder, bare.
  const bare = fits("const a=new URL(`pic.png`,import.meta.url),b={src:`dot.svg`},c={poster:'./pic.png#t=1'};");
  expect(bare).toContain(`new URL(\`${png}\`,import.meta.url)`);
  expect(bare).toContain(`src:\`${svg}\``);
  expect(bare).toContain(`poster:'${png}#t=1'`);
  // Also inside a longer text: CSS, a list of pictures, HTML, and between parts put together later.
  const long = fits(
    'x={backgroundImage:"url(/assets/pic.png)"};y={srcSet:"/dot.svg 1x, /assets/pic.png 2x"};z=\'<img src="/dot.svg" alt="/dot.svg">\';w=`${n}px url("/assets/pic.png")`;',
  );
  expect(long).toContain(`"url(${png})"`);
  expect(long).toContain(`"${svg} 1x, ${png} 2x"`);
  expect(long).toContain(`'<img src="${svg}" alt="/dot.svg">'`);
  expect(long).toContain(`\`\${n}px url("${png}")\``);

  // Left alone: a key of an object, a text equal to such a key, and the name of a property.
  const glob = 'const all=Object.assign({"./pics/1.png":`/assets/pic.png`,"/dot.svg":1});';
  expect(fits(`${glob}x={src:all["./pics/1.png"]};y=all["/dot.svg"];z="/dot.svg";`)).toContain(
    `{"./pics/1.png":\`${png}\`,"/dot.svg":1});x={src:all["./pics/1.png"]};y=all["/dot.svg"];z="/dot.svg";`,
  );
  const names = 'class A{"/dot.svg"(){}}new A()["/dot.svg"]();const a={}["/assets/pic.png"];';
  expect(fits(names)).toContain(`${names}</script>`);
  // So is every name that is no picture, font, sound or film of the finished pages, and every
  // address: whether the page can do without them is seen when it is opened (open-page.mjs).
  for (const code of [
    "x={src:`/gone.png`}",
    'fetch("data.json")',
    "fetch(`${location.origin}/api/items`)",
    'x="/img/"+n+".png"',
    'new Worker("/assets/more.js")',
    'new WebSocket("wss://example.com")',
    'jsx("img",{src:"https://example.com/a.png"})',
    'jsx("a",{href:"/more.html",children:"/gone.png"})',
  ])
    expect(fits(code, { "data.json": "{}", "img/1.png": "png", "assets/more.js": "1", "more.html": "<p>" }), code).toContain(`${code}</script>`);
  // Many small runs of the tool, next to a Rust build in ./check.
  // And in a release from folders shared from Windows, which are read slowly.
}, 300_000);
