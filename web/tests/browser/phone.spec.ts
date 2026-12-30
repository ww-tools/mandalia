import { expect, type Page, test } from "@playwright/test";

/** A made-up phone address. The page is served there by the test's own server. */
const PHONE = "https://mac.tail1234.ts.net";

test.use({ viewport: { width: 390, height: 844 } });

async function atThePhone(page: Page, baseURL: string): Promise<void> {
  await page.route(`${PHONE}/**`, async (route) => {
    const url = route.request().url().replace(PHONE, baseURL);
    // A stream never ends, so it cannot be handed over as one answer.
    if (url.endsWith("/api/v1/stream")) return route.abort();
    await route.fulfill({ response: await route.fetch({ url }) });
  });
}

test("Links to products follow how the page was opened: the phone's port there, the short name on the computer.", async ({ page, request, baseURL }) => {
  await request.post("/test/reset", { data: {} });
  const state = await (await request.get("/api/v1/state")).json();
  const p = state.products.find((one: { run_state: string }) => one.run_state === "running");
  const there = `${PHONE}:${10000 + p.id}`;
  const open = page.locator(`a[href="${there}"]`);
  await atThePhone(page, baseURL ?? "");

  for (const path of ["/", `/products/${p.key}`]) {
    await page.goto(PHONE + path);
    await expect(open.first()).toBeVisible();
    await expect(page.getByRole("link", { name: there.slice("https://".length) }).first()).toHaveAttribute("href", there);
    await expect(page.locator('a[href*=".localhost"]')).toHaveCount(0);
    await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: `test-results/phone${path === "/" ? "-home" : "-product"}.png` });
  }

  await page.goto(`${PHONE}/products/${p.key}/how-it-runs`);
  await page.getByRole("button", { name: "Rename" }).click();
  await page.getByRole("textbox", { name: "Name of the product" }).fill("Chess night");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("dialog")).toContainText("Its address on your computer becomes chess-night.localhost.");
  await expect(page.getByRole("dialog")).toContainText("On your phone it stays the same.");
  await page.screenshot({ path: "test-results/phone-rename.png" });

  await page.goto("/");
  await expect(page.locator(`a[href="http://${p.slug}.localhost:${new URL(baseURL ?? "").port}"]`).first()).toBeVisible();
});
