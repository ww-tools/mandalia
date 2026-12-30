// Pictures of every page, to be looked at. Needs `npm run build` first. Usage: node tests/shots.ts [name part]
// The README's two pictures: after the build, `node tests/shots.ts readme`, then copy shots/readme-board.png to
// ../docs/pictures/board.png and shots/readme-plan.png to ../docs/pictures/plan.png.
import { spawn } from "node:child_process";
import { mkdirSync } from "node:fs";
import { chromium, type Page } from "@playwright/test";

const BASE = "http://localhost:7799";
const OUT = new URL("./shots/", import.meta.url).pathname;
const only = process.argv[2] ?? "";

interface Shot {
  name: string;
  path: string;
  width?: number;
  /** Pixels for each point, 1 when left out. */
  deviceScaleFactor?: number;
  settings?: Record<string, unknown>;
  state?: Record<string, unknown>;
  act?: (page: Page) => Promise<unknown>;
  /** The whole page, not just the window. */
  full?: boolean;
}

const LAMP = { light: "lamplight" };
const SAGE = { colors: "sage" };
const PAGES: Shot[] = [
  { name: "home", path: "/" },
  { name: "board", path: "/board" },
  { name: "board-ticket", path: "/board?product=PDF&ticket=PDF-8" },
  { name: "board-new", path: "/board?ticket=new" },
  { name: "list", path: "/list" },
  { name: "timeline", path: "/timeline", full: true },
  { name: "ticket", path: "/ticket/PDF-8", full: true },
  { name: "ticket-question", path: "/ticket/PDF-10" },
  { name: "plan-question", path: "/plan/3" },
  { name: "plan-draft", path: "/plan/2" },
  { name: "reports", path: "/reports?product=PDF" },
  { name: "settings-look", path: "/settings/look" },
  { name: "settings-claude", path: "/settings/claude" },
  { name: "product", path: "/products/PDF", full: true },
  { name: "product-milestones", path: "/products/PDF/milestones" },
  { name: "product-areas", path: "/products/PDF/areas" },
  { name: "product-releases", path: "/products/PDF/releases", full: true },
  { name: "product-how-it-runs", path: "/products/BOOK/how-it-runs", full: true },
  { name: "settings-rules", path: "/settings/rules" },
  { name: "settings-github", path: "/settings/github" },
  { name: "product-on-github", path: "/products/PDF/how-it-runs", full: true },
  { name: "settings-backups", path: "/settings/backups" },
  { name: "setup", path: "/", settings: { setup_done: false, terms_accepted_at: null, person_name: "" }, full: true },
];
const CHANGED = "Something was changed on GitHub, so mandalia stopped updating it there.";
const NO_FIT =
  "The changes on GitHub do not fit the finished work: both changed the same lines in src/pages/Home.tsx. Neither is copied to the other, and both are kept. To join them, undo the change to those lines on GitHub.";

const SHOTS: Shot[] = [
  ...PAGES,
  { name: "readme-board", path: "/board?product=PDF", deviceScaleFactor: 2 },
  { name: "readme-plan", path: "/plan/2", deviceScaleFactor: 2 },
  {
    name: "home-problem",
    path: "/",
    state: {
      problems: [
        {
          fingerprint: "x",
          message: "Docker is not running.",
          fix: "Start Docker Desktop. Work goes on by itself after that.",
          first_at: "",
          last_at: "",
          count: 3,
        },
      ],
    },
  },
  ...[1040, 1920, 390].flatMap((width) =>
    ["home", "board"].flatMap((page) => [
      { name: `${page}-${width}`, path: page === "home" ? "/" : "/board", width },
      { name: `${page}-${width}-lamplight`, path: page === "home" ? "/" : "/board", width, settings: LAMP },
    ]),
  ),
  ...["home", "board"].flatMap((page) => [
    { name: `${page}-lamplight`, path: page === "home" ? "/" : "/board", settings: LAMP },
    { name: `${page}-sage`, path: page === "home" ? "/" : "/board", settings: SAGE },
    { name: `${page}-sage-lamplight`, path: page === "home" ? "/" : "/board", settings: { ...SAGE, ...LAMP } },
    ...[1040, 1920, 390].map((width) => ({
      name: `${page}-${width}-sage-lamplight`,
      path: page === "home" ? "/" : "/board",
      width,
      settings: { ...SAGE, ...LAMP },
    })),
  ]),
  {
    name: "list-chosen",
    path: "/list?sort=-priority",
    act: (p) =>
      p
        .getByLabel("Choose PDF-12")
        .check()
        .then(() => p.getByLabel("Choose PDF-11").check()),
  },
  { name: "board-menu", path: "/board", act: (p) => p.getByRole("button", { name: "Move PDF-12" }).click() },
  { name: "plan-thinking", path: "/plan/2", act: (p) => p.getByRole("button", { name: "Approve" }).click() },
  { name: "plan-change", path: "/plan/2", act: (p) => p.getByRole("button", { name: "Change something" }).click() },
  { name: "home-change", path: "/", act: (p) => p.getByRole("button", { name: "Ask for a change" }).click() },
  { name: "home-unreachable", path: "/", act: (p) => post("/test/mode", { mode: "down" }).then(() => p.waitForTimeout(1500)) },
  { name: "rule-form", path: "/settings/rules", act: (p) => p.getByRole("button", { name: "Add a rule" }).click() },
  { name: "ticket-done", path: "/ticket/PDF-4" },
  { name: "ticket-help", path: "/board?ticket=PDF-8", act: (p) => p.getByRole("button", { name: "About finished when" }).click() },
  { name: "timeline-390", path: "/timeline", width: 390 },
  { name: "reports-390", path: "/reports", width: 390, full: true },
  { name: "product-390", path: "/products/PDF", width: 390, full: true },
  {
    name: "no-session",
    path: "/",
    act: (p) =>
      post("/test/mode", { mode: "no_session" })
        .then(() => p.reload())
        .then(() => p.waitForTimeout(800)),
  },
  { name: "list-390", path: "/list", width: 390 },
  ...[1280, 390].flatMap((width) => [
    { name: `github-note-${width}`, path: "/products/BOOK/how-it-runs", width, full: true },
    { name: `github-off-${width}`, path: "/products/KTM/how-it-runs", width, full: true },
    {
      name: `github-question-${width}`,
      path: "/products/PDF/how-it-runs",
      width,
      full: true,
      act: () => post("/test/github-question", { key: "PDF" }),
    },
    {
      name: `github-unconnected-${width}`,
      path: "/products/PDF/how-it-runs",
      width,
      full: true,
      state: { github: { connected: false } },
    },
    { name: `github-home-${width}`, path: "/", width, full: true },
    ...[
      { name: "changes-home", path: "/", note: CHANGED, ask: true },
      { name: "changes-settings", path: "/products/PDF/how-it-runs", note: CHANGED, ask: true },
      { name: "changes-not-now", path: "/products/PDF/how-it-runs", note: CHANGED, ask: false },
      { name: "changes-no-fit", path: "/", note: NO_FIT, ask: false },
    ].map((s) => ({
      name: `github-${s.name}-${width}`,
      path: s.path,
      width,
      full: true,
      act: () => post("/test/github-changes", { key: "PDF", note: s.note, ask: s.ask }),
    })),
    { name: `github-connect-${width}`, path: "/settings/github", width, act: () => post("/test/github", { state: "idle" }) },
  ]),
  // A library and the yes to publishing it: the question, then what its page says, also after stopping.
  ...[{ width: 1280 }, { width: 390 }, { width: 1280, settings: LAMP }].flatMap(({ width, settings }) => {
    const shot = { path: "/products/BOOK/how-it-runs", width, settings };
    const end = `${width}${settings ? "-lamplight" : ""}`;
    const said = (publish_package: boolean) => (p: Page) =>
      fetch(`${BASE}/api/v1/products/BOOK`, { method: "PATCH", body: JSON.stringify({ publish_package }) }).then(() => p.reload());
    return [
      { ...shot, name: `library-ask-${end}`, act: (p: Page) => p.getByRole("button", { name: "Publish it for everyone" }).click() },
      { ...shot, name: `library-published-${end}`, full: true, act: said(true) },
      {
        ...shot,
        name: `library-package-${end}`,
        full: true,
        act: (p: Page) =>
          fetch(`${BASE}/api/v1/products/BOOK`, { method: "PATCH", body: JSON.stringify({ publish_package: true, package_only: true }) }).then(() =>
            p.reload(),
          ),
      },
      { ...shot, name: `library-stopped-${end}`, full: true, act: (p: Page) => said(true)(p).then(() => said(false)(p)) },
      {
        // The question for the other way than the one a version is out in.
        ...shot,
        name: `library-change-${end}`,
        act: async (p: Page) => {
          await said(true)(p).then(() => said(false)(p));
          await p.getByRole("button", { name: "Publish it for everyone" }).click();
          await p.getByRole("radio", { name: "Only the package" }).check();
        },
      },
    ];
  }),
  { name: "ticket-390", path: "/board?ticket=PDF-8", width: 390 },
  { name: "plan-390", path: "/plan/3", width: 390, full: true },
  { name: "draft-1920", path: "/plan/2", width: 1920 },
  { name: "ticket-1920", path: "/ticket/PDF-8", width: 1920 },
  { name: "list-1920", path: "/list", width: 1920 },
  { name: "board-largest", path: "/board", settings: { text_size: "largest" } },
];

const post = (path: string, body: unknown): Promise<Response> => fetch(BASE + path, { method: "POST", body: JSON.stringify(body) });

mkdirSync(OUT, { recursive: true });
const server = spawn("node", ["tests/mock/server.ts"], { stdio: "inherit" });
for (let tries = 0; tries < 50 && !(await fetch(BASE).catch(() => null)); tries++) await new Promise((r) => setTimeout(r, 100));
const browser = await chromium.launch();
for (const shot of SHOTS.filter((s) => s.name.includes(only))) {
  await post("/test/reset", {});
  await post("/test/state", { ...shot.state, settings: shot.settings });
  const page = await browser.newPage({
    viewport: { width: shot.width ?? 1280, height: shot.width === 390 ? 844 : shot.width === 1920 ? 1080 : 800 },
    deviceScaleFactor: shot.deviceScaleFactor ?? 1,
  });
  page.on(
    "console",
    (m) => m.type() === "error" && !shot.name.includes("unreachable") && !shot.name.includes("session") && console.log(`${shot.name}: ${m.text()}`),
  );
  await page.goto(BASE + shot.path);
  await page.waitForTimeout(500);
  await shot.act?.(page);
  if (shot.act !== undefined) await page.waitForTimeout(400);
  await page.evaluate(() => document.fonts.ready);
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  if (wide > 0) console.log(`${shot.name} is ${wide} px too wide`);
  await page.screenshot({ path: `${OUT}${shot.name}.png`, fullPage: shot.full ?? false });
  await page.close();
}
await browser.close();
server.kill();
