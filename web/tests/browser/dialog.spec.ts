import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import react from "@vitejs/plugin-react";
import { createServer, type ViteDevServer } from "vite";

// The template's packages are not installed here: web/ serves its parts with its own, which are the same.
const web = join(import.meta.dirname, "../..");
const template = join(web, "../template");

/** A small page of the template's Dialog and Toasts. window.say shows a message. */
const smallPage = `
import { createElement as h, StrictMode, useState } from "react";
import { createRoot } from "react-dom/client";
import { Dialog } from "${template}/src/ui/Dialog.tsx";
import { toast, Toasts } from "${template}/src/ui/Toast.tsx";
import "${template}/src/style.css";
import "${template}/src/ui/ui.css";

window.say = toast;
function App() {
  const [open, setOpen] = useState(false);
  return h("main", { className: "page" },
    h("button", { className: "button", onClick: () => setOpen(true) }, "Add"),
    h(Dialog, { title: "New entry", open, onClose: () => setOpen(false) },
      h("label", { className: "labeled" }, "Name", h("input", { className: "field" })),
      h("button", { className: "button main", onClick: () => { toast("Saved"); setOpen(false); } }, "Save")));
}
createRoot(document.getElementById("root")).render(h(StrictMode, null, h(App), h(Toasts)));
`;

let server: ViteDevServer;
let url: string;

test.beforeAll(async () => {
  server = await createServer({
    configFile: false,
    root: web,
    appType: "custom",
    logLevel: "error",
    server: { port: 0, fs: { allow: [web, template] } },
    resolve: { dedupe: ["react", "react-dom", "@fontsource/averia-sans-libre", "@fontsource/averia-serif-libre", "@fontsource/courier-prime"] },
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

test("messages can be closed while a dialog is open", async ({ page }) => {
  await page.goto(url);
  await say(page, "Before one");
  await say(page, "Before two");
  await expect(page.locator(".toast")).toHaveCount(2);
  await page.getByRole("button", { name: "Add" }).click();
  const name = page.getByLabel("Name");
  await expect(name).toBeFocused();
  await name.fill("Rhubarb");
  await say(page, "After one");
  await say(page, "After two");
  await expect(page.locator(".toast")).toHaveCount(4);

  // By mouse: pointing spreads the pile, then the older ones can be pressed.
  await message(page, "After two").hover();
  await expect(page.locator(".toasts")).toHaveAttribute("data-open", "true");
  await close(page, "Before one").click({ timeout: 3000 });
  await close(page, "After one").click({ timeout: 3000 });
  await expect(page.locator(".toast")).toHaveCount(2);

  // By keyboard: Tab from the field reaches the messages, and after the last one the focus is back.
  await name.focus();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(close(page, "After two")).toBeFocused();
  await expect(page.locator(".toasts")).toHaveAttribute("data-open", "true");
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
  await expect(message(page, "Not sent")).toHaveCount(1);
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

  await expect(message(page, "Not sent")).toHaveCount(1);
  await close(page, "Not sent").click({ timeout: 3000 });
  await expect(message(page, "Not sent")).toHaveCount(0);
});
