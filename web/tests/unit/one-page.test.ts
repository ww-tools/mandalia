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
  expect(refused({ "assets/app.js": 'import("./more.js")', "assets/more.js": "1" })).toContain("split into several files");
  expect(refused({ "assets/app.js": 'new Worker("/assets/work.js")', "assets/work.js": "1" })).toContain("split into several files");
  expect(refused({ "assets/app.js": 'fetch("/api/items")' })).toContain("server of its own");
  expect(refused({ "index.html": html.replace("/dot.svg", "https://example.com/a.png") })).toContain("from elsewhere");

  // The same, in the other ways a real build writes a name.
  const bare = execFileSync(
    process.execPath,
    [tool, pages({ ...good, "assets/app.js": "const a=new URL(`pic.png`,import.meta.url),b={src:`dot.svg`},c={download:`list.csv`};" }), "x"],
    { encoding: "utf8" },
  );
  expect(bare).toContain("new URL(`data:image/png;base64,");
  expect(bare).toContain("src:`data:image/svg+xml;base64,");
  expect(bare).toContain("download:`list.csv`");
  const says = (code: string, why: string, more: Record<string, string> = {}) => expect(refused({ "assets/app.js": code, ...more })).toContain(why);
  says("x={src:`/gone.png`}", "missing: /gone.png");
  says("x={src:`gone.png`}", "missing: gone.png");
  says("x={srcSet:`/dot.svg 1x, /gone.png 2x`}", "missing: /gone.png");
  says("new URL(`gone.png`,import.meta.url)", "missing: gone.png");
  says("fetch(`data.json`)", "reads the file data.json", { "data.json": "{}" });
  says("fetch(`other`)", "reads from a server");
  says("fetch(`${location.origin}/api/items`)", "server of its own");
  says("const base=`/api`;", "server of its own");
  says("x=`/img/${n}.png`", "file names together", { "img/1.png": "png" });
  says('x="/img/"+n+".png"', "file names together", { "img/1.png": "png" });

  // What a name is depends on where it stands: a key to look something up with is not a file.
  const fits = (code: string, more: Record<string, string> = {}) =>
    execFileSync(process.execPath, [tool, pages({ ...good, "assets/app.js": code, ...more }), "x"], { encoding: "utf8" });
  const png = `data:image/png;base64,${btoa("png")}`;
  const glob = 'const all=Object.assign({"./pics/1.png":`/assets/pic.png`});';
  expect(fits(`${glob}x={src:all["./pics/1.png"]}`)).toContain(`{"./pics/1.png":\`${png}\`}`);
  expect(fits(`${glob}x={src:all[\`./pics/\${n}.png\`]}`)).toContain(png);
  expect(
    fits(`${glob}const key="./pics/2.png";x=all[key]??Object.keys(all).find((k)=>k.endsWith("/2.png"))`.replace("./pics/2.png", "./pics/1.png")),
  ).toContain(png);
  fits('jsx("p",{children:["/gone.png"," is gone"]})');

  // Nothing a picture loads may come from elsewhere, wherever its address is written.
  const far = "https://example.com/a";
  for (const code of [
    `jsx("img",{src:"${far}.png"})`,
    `jsx("img",{src:\`${far}/\${n}\`})`,
    `jsx("img",{srcSet:"/dot.svg 1x, ${far}.png 2x"})`,
    `jsx("video",{poster:"${far}.png"})`,
    `x={backgroundImage:"url(${far}.png)"}`,
    `picture.src="${far}"`,
    `const pic="${far}";jsx("img",{src:pic})`,
    `const list=[{photo:"${far}"}];list.map((e)=>jsx("img",{src:e.photo}))`,
    `const list=["${far}"];list.map((e)=>jsx("img",{src:e}))`,
    `const Card=({photo:e})=>jsx("img",{src:e});jsx(Card,{photo:"${far}"})`,
    `const [e,t]=useState("${far}");jsx("img",{src:e})`,
    `x={__html:'<img src="${far}">'}`,
  ])
    expect(refused({ "assets/app.js": code }), code).toContain(`from elsewhere (${far}`);
  // A link may lead anywhere, also from the same list as a picture.
  fits(`jsx("a",{href:"${far}.png",children:"${far}.png"})`);
  fits(`[{url:"${far}",pic:"/dot.svg"}].map((e)=>jsx("a",{href:e.url,children:jsx("img",{src:e.pic})}))`);
  // A first value that can change is not the only one.
  says("const [n,set]=useState(`1`);jsx(`img`,{src:`/img/${n}.png`})", "file names together", { "img/1.png": "png" });
  says('jsx("use",{href:"/dot.svg#a"})', "drawing out of another");
  says('jsx("a",{href:"/more.html"})', "more than one page", { "more.html": "<p>" });
  // Many small runs of the tool, next to a Rust build in ./check.
}, 60_000);
