import { expect, type Page, test } from "@playwright/test";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
  await request.post("/test/itself", { data: {} });
});

const row = (page: Page) => page.getByRole("listitem").filter({ has: page.getByRole("heading", { name: /^mandalia/ }) });

test("mandalia's own row on Home is the app being used: its version, Open to Home and no Start or Stop", async ({ page }) => {
  await page.goto("/");
  const own = row(page);
  await expect(own.getByRole("heading")).toHaveText("mandalia 0.15.0");
  await expect(own).toContainText("This is the app you are using");
  await expect(own).not.toContainText("Running");
  await expect(own).not.toContainText("localhost");
  await expect(own.getByRole("button", { name: /^(Start|Stop)$/ })).toHaveCount(0);
  await expect(own.getByRole("link", { name: "Open" })).toHaveAttribute("href", "/");
  await expect(own.getByRole("link", { name: "Open" })).not.toHaveAttribute("target", "_blank");
  await expect(own.getByRole("button", { name: "Ask for a change" })).toBeVisible();

  await page.goto("/products/MDL");
  await expect(page.getByText("This is the app you are using")).toBeVisible();
  await page.getByRole("link", { name: "Open", exact: true }).click();
  await expect(page).toHaveURL("/");
});

test("A finished ticket says it comes with the next version, and after an update which version it came with.", async ({ page, request }) => {
  await page.goto("/ticket/MDL-2");
  const changed = page.locator(".outcome");
  await expect(changed).toContainText("Comes with the next version of mandalia");
  await expect(changed).not.toContainText("Came with");
  await expect(changed).not.toContainText("in the product");

  // The update: the engine finishes the version it now is.
  await request.patch("/api/v1/releases/91", { data: { released_at: new Date().toISOString() } });
  await page.reload();
  await expect(changed).toContainText("Came with mandalia 0.16.0");
  await expect(changed).not.toContainText("Comes with");

  await page.goto("/ticket/MDL-1");
  await expect(changed).toContainText("Came with mandalia 0.15.0");
  // Another product's ticket says nothing of mandalia's versions.
  await page.goto("/ticket/PDF-4");
  await expect(changed).not.toContainText("mandalia");
});
