// biome-ignore-all lint/suspicious/noTemplateCurlyInString: these are pieces of a built script
import { execFile } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { expect, test } from "@playwright/test";

const tools = join(import.meta.dirname, "../../../images/step");
const made: string[] = [];
test.afterAll(() => {
  for (const d of made) rmSync(d, { recursive: true, force: true });
});

function folder(files: Record<string, string>): string {
  const root = mkdtempSync(join(tmpdir(), "open-page-"));
  made.push(root);
  for (const [name, content] of Object.entries(files)) {
    mkdirSync(dirname(join(root, name)), { recursive: true });
    writeFileSync(join(root, name), content);
  }
  return root;
}

const run = (tool: string, args: string[]) =>
  new Promise<{ code: number | null; out: string; said: string }>((done) => {
    execFile(process.execPath, [join(tools, tool), ...args], { encoding: "utf8", maxBuffer: 64 << 20 }, (e, out, said) =>
      done({ code: e ? ((e.code as number | undefined) ?? null) : 0, out, said }),
    );
  });

// A picture a browser can really draw, so that a page with only this picture is not empty.
const dot = '<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20"><circle id="a" cx="10" cy="10" r="8"/></svg>';
const html = (script = "/assets/app.js") => `<!doctype html><html><head><meta charset="utf-8"><title>x</title>
<script type="module" crossorigin src="${script}"></script></head><body><div id="root"></div></body></html>`;
// What every made-up script starts with, in place of React.
const start = `const root=document.getElementById("root");
const add=(tag,props={},to=root)=>to.appendChild(Object.assign(document.createElement(tag),props));
const useMemo=(make)=>make();`;
const far = "https://example.com/a";
// The page leaves for one made in the browser, which no answer here can stop.
const away = 'location.href=URL.createObjectURL(new Blob(["<p>x</p>"],{type:"text/html"}))';

/** Both tools, as mandalia runs them. Gives the reason, or "" when the page fits. */
async function judged(code: string, more: Record<string, string> = {}): Promise<string> {
  const pages = folder({ "index.html": html(), "assets/app.js": `${start}\n${code}`, "assets/pic.svg": dot, ...more });
  const one = await run("one-page.mjs", [pages, "x"]);
  if (one.code === 2) return one.said;
  if (one.code !== 0) throw new Error(`one-page.mjs: ${one.said}`);
  const page = join(folder({ "page.html": one.out }), "page.html");
  const opened = await run("open-page.mjs", [pages, page]);
  if (opened.code === 0) return "";
  if (opened.code !== 2) throw new Error(`open-page.mjs ended with ${opened.code}: ${opened.said}`);
  expect(opened.said.trim().split("\n")).toHaveLength(1);
  return opened.said;
}

const fits: Record<string, [code: string, more?: Record<string, string>]> = {
  "a picture by name": ['add("img",{src:"/assets/pic.svg",alt:""});'],
  "a picture by glob": ['const all=Object.assign({"./pics/1.svg":"/assets/pic.svg"});for(const n of [1])add("img",{src:all["./pics/"+n+".svg"]});'],
  "a picture by base ./": ['add("img",{src:""+new URL("pic.svg",import.meta.url).href});', { "index.html": html("./assets/app.js") }],
  "a property url that is a picture here and a link there": [
    `const list=[{url:"/assets/pic.svg"},{url:"${far}"}];add("img",{src:list[0].url});add("button",{textContent:"More",onclick:()=>window.open(list[1].url)});`,
  ],
  "a list entry whose src is a link": [`for(const e of [{src:"${far}.png",name:"Elsewhere"}])add("a",{href:e.src,textContent:e.name});`],
  "a link made by a function": [
    `const link=(n)=>"https://example.com/"+n;add("a",{href:link("b"),textContent:"There"});add("button",{textContent:"Go",onclick:()=>{location.href=link("c")}});`,
  ],
  "an id from crypto.randomUUID() while it draws": ['for(const t of ["Milk"])add("p",{id:crypto.randomUUID(),textContent:t});'],
  "a form that script does not stop": ['const f=add("form");add("input",{name:"q"},f);add("button",{textContent:"S"},f);'],
  "buttons that link, reload and leave for a blob:": [
    `add("button",{textContent:"L",onclick:()=>{location.href="https://example.com/"}});add("button",{textContent:"R",onclick:()=>location.reload()});add("button",{textContent:"B",onclick:()=>{${away}}});add("button",{textContent:"H",onclick:()=>add("p",{textContent:"Hello"})});`,
  ],
  "words that come after a moment": ['setTimeout(()=>add("p",{textContent:"Hello"}),1500);'],
  "a blob: picture": [`add("img",{src:URL.createObjectURL(new Blob([${JSON.stringify(dot)}],{type:"image/svg+xml"}))});`],
};

const refused: Record<string, [why: string, code: string, more?: Record<string, string>]> = {
  "/gone.png": ["A file the page needs is missing: /gone.png", 'add("img",{src:"/gone.png"});'],
  'fetch("data.json")': ["reads the file data.json while it runs", 'add("p",{textContent:"Hello"});fetch("data.json");', { "data.json": "{}" }],
  "${location.origin}/api/items": ["needs a server of its own", 'add("p",{textContent:"Hello"});fetch(`${location.origin}/api/items`);'],
  "a picture from elsewhere, written plainly": [`from elsewhere (${far}.png)`, `add("img",{src:"${far}.png"});`],
  "a picture from elsewhere, from a function": [
    `from elsewhere (${far}/1.png)`,
    `const pic=(n)=>["https:","","example.com","a",n+".png"].join("/");add("img",{src:pic(1)});`,
  ],
  "a picture from elsewhere, from useMemo with map": [
    `from elsewhere (${far}/1.png)`,
    `const pics=useMemo(()=>[1,2].map((n)=>({at:"${far}/"+n+".png"})));for(const p of pics)add("img",{src:p.at});`,
  ],
  "a picture from elsewhere, after a button": [
    `from elsewhere (${far}.png)`,
    `add("p",{textContent:"Hello"});add("button",{textContent:"Show",onclick:()=>add("img",{src:"${far}.png"})});`,
  ],
  "a late picture below the fold": [
    `from elsewhere (${far}.png)`,
    `add("p",{textContent:"Hello"});add("div",{style:"height:9000px"});add("img",{loading:"lazy",width:50,height:50,src:"${far}.png"});`,
  ],
  "a late picture below the fold, with smooth scrolling": [
    `from elsewhere (${far}.png)`,
    `document.documentElement.style.scrollBehavior="smooth";add("p",{textContent:"Hello"});add("div",{style:"height:9000px"});add("img",{loading:"lazy",width:50,height:50,src:"${far}.png"});`,
  ],
  // Each visible button is pressed, also after one that takes the page somewhere.
  ...Object.fromEntries(
    Object.entries({
      "a link in the same window": 'location.href="https://example.com/"',
      "a reload": "location.reload()",
      "a form that is sent": 'add("form").submit()',
      "leaving for a blob:": away,
    }).map(([first, does]): [string, [string, string]] => [
      `a picture from elsewhere behind the button after ${first}`,
      [
        `from elsewhere (${far}.png)`,
        `add("button",{textContent:"First",onclick:()=>{${does}}});add("button",{textContent:"Show",onclick:()=>add("img",{src:"${far}.png"})});`,
      ],
    ]),
  ),
  "a name put together": ["puts file names together", 'for(const n of [1])add("img",{src:"/img/"+n+".svg"});', { "img/1.svg": dot }],
  "a worker": ["split into several files", 'add("p",{textContent:"Hello"});new Worker("/assets/work.js");', { "assets/work.js": "postMessage(1)" }],
  "a WebSocket": ["talks to a server", 'add("p",{textContent:"Hello"});new WebSocket("wss://example.com/live");'],
  "a page that shows something only at /": ["opens empty", 'if(location.pathname==="/")add("p",{textContent:"Hello"});'],
  '<use href="/dot.svg#a">': [
    "takes a drawing out of another picture file",
    'add("p",{textContent:"Hello"});const ns="http://www.w3.org/2000/svg";const use=document.createElementNS(ns,"use");use.setAttribute("href","/dot.svg#a");root.appendChild(document.createElementNS(ns,"svg")).appendChild(use);',
    { "dot.svg": dot },
  ],
};

test("a_page_is_judged_by_opening_it", async () => {
  test.setTimeout(240_000);
  const cases = [
    ...Object.entries(fits).map(([name, [code, more]]) => ({ name, why: "", code, more })),
    ...Object.entries(refused).map(([name, [why, code, more]]) => ({ name, why, code, more })),
  ];
  // A browser each, a few at a time.
  const said = new Map<string, string>();
  const next = cases[Symbol.iterator]();
  await Promise.all(
    Array.from({ length: 4 }, async () => {
      for (const c of next) said.set(c.name, await judged(c.code, c.more));
    }),
  );
  for (const c of cases) {
    if (c.why) expect(said.get(c.name), c.name).toContain(c.why);
    else expect(said.get(c.name), c.name).toBe("");
  }
});
