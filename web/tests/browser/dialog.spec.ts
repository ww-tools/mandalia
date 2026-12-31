import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import react from "@vitejs/plugin-react";
import { createServer, type ViteDevServer } from "vite";

// The app has no way to show a message at will, so its messages are served on a small page of their own.
const web = join(import.meta.dirname, "../..");
const vendor = join(web, "../vendor");

/** Petal's Dialog, mandalia's messages and a button where the pile lies. window.say shows a message. */
const smallPage = `
import { createElement as h, StrictMode, useState } from "react";
import { createRoot } from "react-dom/client";
import { Messages } from "${web}/src/app/Messages.tsx";
import { Dialog } from "${vendor}/petal/ui/Dialog.tsx";
import { toast } from "${vendor}/petal/ui/Toast.tsx";
import "${vendor}/petal/base.css";

window.say = toast;
function App() {
  const [open, setOpen] = useState(false);
  const [under, setUnder] = useState(0);
  return h("main", null,
    h("button", { className: "button", onClick: () => setOpen(true) }, "Add"),
    h("button", { className: "button", style: { position: "fixed", right: "40px", bottom: "20px" },
      onClick: () => setUnder(under + 1) }, "Under " + under),
    h(Dialog, { title: "New entry", open, onClose: () => setOpen(false) },
      h("label", { className: "labeled" }, "Name", h("input", { className: "field" })),
      h("button", { className: "button main", onClick: () => { toast("Saved"); setOpen(false); } }, "Save")));
}
createRoot(document.getElementById("root")).render(h(StrictMode, null, h(App), h(Messages)));
`;

let server: ViteDevServer;
let url: string;

test.beforeAll(async () => {
  server = await createServer({
    configFile: false,
    root: web,
    appType: "custom",
    logLevel: "error",
    // Each worker has a server, and none of them watches or reloads.
    server: { port: 0, hmr: false, watch: null, fs: { allow: [web, vendor] } },
    resolve: { dedupe: ["react", "react-dom"] },
    optimizeDeps: { noDiscovery: true, include: ["react", "react-dom", "react-dom/client", "react/jsx-dev-runtime"] },
    plugins: [
      react(),
      {
        name: "dialog-page",
        resolveId: (id) => (id === "/dialog-page.js" ? id : undefined),
        load: (id) => (id === "/dialog-page.js" ? smallPage : undefined),
        configureServer: (vite) => {
          vite.middlewares.use("/dialog", (_req, res, next) => {
            const html = `<!doctype html><title>x</title><div id="root"></div><script type="module" src="/dialog-page.js"></script>`;
            vite.transformIndexHtml("/dialog", html).then((done) => {
              res.setHeader("content-type", "text/html; charset=utf-8");
              res.end(done);
            }, next);
          });
        },
      },
    ],
  });
  await server.listen();
  url = `${server.resolvedUrls?.local[0]}dialog`;
});
test.afterAll(() => server.close());

const say = (page: Page, text: string, kind: "done" | "problem" = "problem") =>
  page.evaluate(([t, k]) => (window as unknown as { say: (t?: string, k?: string) => void }).say(t, k), [text, kind]);
const message = (page: Page, text: string) => page.locator(".toast", { hasText: text });
const close = (page: Page, text: string) => message(page, text).getByRole("button", { name: "Close" });
const pile = (page: Page) => page.locator(".toasts");
const spread = (page: Page, open: boolean) => expect(pile(page)).toHaveAttribute("data-open", String(open));
/** Longer than the pile takes to move (180 ms), with the pointer at rest. */
const rest = (page: Page) => page.waitForTimeout(400);
const under = (page: Page) => page.getByRole("button", { name: /^Under/ });

async function two(page: Page) {
  await say(page, "Before one");
  await say(page, "Before two");
  await expect(page.locator(".toast")).toHaveCount(2);
}

test("messages can be closed while a dialog is open", async ({ page }) => {
  await page.goto(url);
  await two(page);
  await page.getByRole("button", { name: "Add" }).click();
  const name = page.getByLabel("Name");
  await expect(name).toBeFocused();
  await name.fill("Rhubarb");
  await say(page, "After one");
  await say(page, "After two");
  await expect(page.locator(".toast")).toHaveCount(4);

  // By mouse: pointing spreads the pile, then the older ones can be pressed.
  await message(page, "After two").hover();
  await spread(page, true);
  await close(page, "Before one").click({ timeout: 3000 });
  await close(page, "After one").click({ timeout: 3000 });
  await expect(page.locator(".toast")).toHaveCount(2);

  // By keyboard: Tab from the field reaches the messages, and after the last one the focus is back.
  await name.focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(close(page, "After two")).toBeFocused();
  await spread(page, true);
  await page.keyboard.press("Enter");
  await expect(close(page, "Before two")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator(".toast")).toHaveCount(0);
  expect(await page.evaluate(() => !!document.activeElement?.closest("dialog"))).toBe(true);
  await expect(page.locator("dialog")).toHaveAttribute("open");
  await expect(name).toHaveValue("Rhubarb");

  // Where the person was before the messages is behind a dialog opened since.
  await page.keyboard.press("Escape");
  await expect(page.locator("dialog")).not.toHaveAttribute("open");
});

test("the pile stays spread out after a message is closed by mouse", async ({ page }) => {
  for (const [dialog, motion] of [
    [false, "no-preference"],
    [true, "no-preference"],
    [false, "reduce"],
  ] as const) {
    await page.emulateMedia({ reducedMotion: motion });
    await page.goto(url);
    if (dialog) await page.getByRole("button", { name: "Add" }).click();
    await two(page);
    await say(page, "Before three");
    await message(page, "Before three").hover();
    // The oldest lies on top of the spread pile. A click by place leaves the pointer where it is.
    for (const [top, left] of [
      ["Before one", 2],
      ["Before two", 1],
    ] as const) {
      await close(page, top).click({ timeout: 3000 });
      await rest(page);
      await spread(page, true);
      await expect(page.locator(".toast")).toHaveCount(left);
    }
    await close(page, "Before three").click({ timeout: 3000 });
    await expect(page.locator(".toast")).toHaveCount(0);
  }
});

test("the pile folds up when the pointer leaves and covers nothing when empty", async ({ page }) => {
  await page.clock.install();
  await page.goto(url);
  await two(page);
  await page.clock.runFor(200);
  await say(page, "News", "done");
  await page.clock.runFor(200);
  await message(page, "News").hover();
  await close(page, "Before one").click();
  await rest(page);
  await page.clock.runFor(6000);
  await spread(page, true);
  await expect(message(page, "News")).toHaveCount(1);

  // Away from the pile: it folds, and news goes after its five seconds.
  await page.mouse.move(100, 300);
  await spread(page, false);
  await page.clock.runFor(5500);
  await expect(message(page, "News")).toHaveCount(0);
  const height = () => page.locator(".toast-pile").evaluate((e) => e.getBoundingClientRect().height);
  const only = async () => (await message(page, "Before two").boundingBox())?.height ?? 0;
  await expect.poll(async () => (await height()) - (await only())).toBeLessThan(2);

  // The last one closed by mouse, with the pointer resting: the page under the pile can be pressed.
  await say(page, "Last");
  await page.clock.runFor(200);
  await message(page, "Last").hover();
  await close(page, "Before two").click();
  await page.clock.runFor(400);
  await close(page, "Last").click();
  await expect(page.locator(".toast")).toHaveCount(0);
  await expect.poll(height).toBe(0);
  await under(page).click({ timeout: 3000 });
  await expect(under(page)).toHaveText("Under 1");

  // The last one closed by keyboard while the pointer keeps the pile spread.
  await say(page, "One");
  await say(page, "Two");
  await page.clock.runFor(200);
  await message(page, "Two").hover();
  await close(page, "One").click();
  await close(page, "Two").focus();
  await page.keyboard.press("Enter");
  await expect.poll(height).toBe(0);
  await under(page).click({ timeout: 3000 });
  await expect(under(page)).toHaveText("Under 2");
});

test("a tap spreads the pile and a tap elsewhere folds it, also after closing", async ({ browser }) => {
  const context = await browser.newContext({ hasTouch: true, viewport: { width: 390, height: 700 } });
  const page = await context.newPage();
  await page.goto(url);
  await two(page);
  await say(page, "Before three");
  await message(page, "Before three").locator("span").tap();
  await spread(page, true);
  await close(page, "Before one").tap();
  await expect(page.locator(".toast")).toHaveCount(2);
  await page.touchscreen.tap(20, 300);
  await spread(page, false);
  await expect(page.locator(".toast-pile")).not.toHaveAttribute("style", /min-height/);
  await context.close();
});

test("a message outlives the dialog it was shown over", async ({ page }) => {
  await page.clock.install();
  await page.goto(url);
  await page.getByRole("button", { name: "Add" }).click();
  await say(page, "Not sent");
  await page.clock.runFor(200);
  await close(page, "Not sent").click({ trial: true, timeout: 3000 });
  await close(page, "Not sent").focus();
  await page.keyboard.press("Escape");
  await expect(page.locator("dialog")).not.toHaveAttribute("open");
  await expect(message(page, "Not sent")).toBeVisible();

  // News shown as the dialog closes goes after its five seconds, also when the dialog opens again meanwhile.
  await page.getByRole("button", { name: "Add" }).click();
  await page.getByRole("button", { name: "Save" }).click();
  await page.clock.runFor(200);
  await expect(message(page, "Saved")).toHaveCount(1);
  await page.clock.runFor(2500);
  await page.getByRole("button", { name: "Add" }).click();
  await page.clock.runFor(1500);
  await expect(message(page, "Saved")).toHaveCount(1);
  await page.clock.runFor(1500);
  await expect(message(page, "Saved")).toHaveCount(0);
  await page.getByRole("button", { name: "Save" }).click();
  await page.clock.runFor(6000);

  await close(page, "Not sent").click({ timeout: 3000 });
  await expect(message(page, "Not sent")).toHaveCount(0);
});
