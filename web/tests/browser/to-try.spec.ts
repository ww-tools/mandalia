import { expect, test } from "@playwright/test";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

test("Home asks to try a finished milestone until the person says they did", async ({ page }) => {
  await page.goto("/");
  const ask = page.getByRole("region", { name: "Ready for you to try" });
  await expect(ask).toContainText("“Put files together” is finished");
  await expect(ask).toContainText("In PDF Binder");
  await expect(ask).toContainText("Drop two files on the page and press Save.");
  await expect(ask.getByRole("link", { name: "Open", exact: true })).toHaveAttribute("href", /pdf-binder/);
  await expect(ask.getByRole("button", { name: "Stop" })).toHaveCount(0);
  await ask.getByRole("button", { name: "I tried it" }).click();
  await expect(ask).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole("heading", { name: "Your products" })).toBeVisible();
  await expect(ask).toHaveCount(0);
});
