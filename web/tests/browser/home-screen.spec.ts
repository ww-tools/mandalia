import { existsSync, readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";

test("The built page names a 180 px touch icon and a manifest whose name, start address and icons all load under mandalia's own content security policy.", async ({
  page,
  request,
}) => {
  await request.post("/test/reset", { data: {} });
  const refused: string[] = [];
  page.on("console", (said) => said.text().includes("Content Security Policy") && refused.push(said.text()));
  const answer = await page.goto("/");

  // The policy the test server sends is the engine's, word for word. A release runs the web tests without crates/.
  const policy = answer?.headers()["content-security-policy"] ?? "";
  expect(policy).toContain("default-src 'self'");
  const engine = "../crates/app/src/server.rs";
  if (existsSync(engine)) expect(readFileSync(engine, "utf8")).toContain(`"${policy}"`);

  /** The size the picture at this address really has, loaded by the page itself. */
  const size = (address: string) =>
    page.evaluate(async (src) => {
      const picture = new Image();
      picture.src = src;
      await picture.decode();
      return `${picture.naturalWidth}x${picture.naturalHeight}`;
    }, address);
  const touch = await page.locator('link[rel="apple-touch-icon"]').getAttribute("href");
  expect(await size(touch ?? "")).toBe("180x180");

  // Asked of the browser, which fetches the manifest under the page's policy.
  const browser = await page.context().newCDPSession(page);
  const manifest = await browser.send("Page.getAppManifest");
  expect(manifest.url).toMatch(/\/manifest\.webmanifest$/);
  expect(manifest.errors).toEqual([]);
  const named = JSON.parse(manifest.data ?? "{}") as { name: string; start_url: string; display: string; icons: { src: string; sizes: string }[] };
  expect(named.name).toBe("mandalia");
  expect(named.display).toBe("standalone");
  expect(named.icons.map((i) => i.sizes)).toEqual(["192x192", "512x512"]);
  for (const icon of named.icons) expect(await size(icon.src)).toBe(icon.sizes);
  expect((await page.goto(named.start_url))?.ok()).toBe(true);
  await expect(page.getByRole("link", { name: "mandalia", exact: true })).toBeVisible();
  expect(refused).toEqual([]);
});

test.describe("on a phone", () => {
  test.use({ viewport: { width: 390, height: 844 } });

  test("Home, the board, an open ticket and Settings each have a way back in sight, and a product opens beside mandalia.", async ({ page, request }) => {
    await request.post("/test/reset", { data: {} });
    const bar = page.getByRole("banner");
    for (const [path, name] of [
      ["/", "home"],
      ["/board", "board"],
      ["/board?ticket=PDF-8", "ticket"],
      ["/ticket/PDF-8", "ticket-page"],
      ["/settings", "settings"],
    ] as const) {
      await page.goto(path);
      // The panel of an open ticket lies over the bar and has its own way out.
      const ways =
        name === "ticket"
          ? [page.getByRole("link", { name: "Close" })]
          : [bar.getByRole("link", { name: "mandalia" }), bar.getByRole("button", { name: /Pages of mandalia/ })];
      for (const way of ways) await expect(way).toBeInViewport();
      await page.screenshot({ path: `test-results/home-screen-${name}.png` });
      // Still there at the end of the page.
      await page.mouse.move(195, 420);
      await page.mouse.wheel(0, 20_000);
      for (const way of ways) await expect(way).toBeInViewport();
    }

    // Without this the phone keeps the page clear of its notch and home bar by itself.
    await expect(page.locator('meta[name="viewport"]')).not.toHaveAttribute("content", /viewport-fit/);

    await page.goto("/");
    const open = page.getByRole("link", { name: "Open", exact: true }).and(page.locator('[href^="http"]'));
    await expect(open.first()).toHaveAttribute("target", "_blank");
  });

  test("The bar above the page on a phone takes the color of the chosen light.", async ({ page, request }) => {
    await request.post("/test/reset", { data: {} });
    await request.post("/test/state", { data: { settings: { light: "lamplight" } } });
    await page.goto("/");
    const ground = () => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--ground").trim());
    await expect(page.locator("html")).toHaveAttribute("data-light", "lamplight");
    const bar = page.locator('meta[name="theme-color"]');
    await expect.poll(async () => (await bar.getAttribute("content")) === (await ground())).toBe(true);
    const sage = await ground();
    await request.post("/test/state", { data: { settings: { colors: "plum" } } });
    await expect.poll(ground).not.toBe(sage);
    await expect.poll(async () => (await bar.getAttribute("content")) === (await ground())).toBe(true);
  });
});
