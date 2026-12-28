import { expect, test } from "@playwright/test";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

test("Home and the product's page show the number beside the product's name", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "PDF Binder 0.2.0 and 3 later changes" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Book Club Votes 0.1.0" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Keep track of my plants" })).toHaveText("Keep track of my plants");
  await page.goto("/products/PDF");
  await expect(page.getByRole("link", { name: "0.2.0 and 3 later changes" })).toBeVisible();
  await page.goto("/products/PDF/releases");
  await expect(page.getByRole("list", { name: "New in 0.2.0" })).toContainText("Pages can now be turned the right way up.");
});

test("a version is added, renamed, described and removed, and one with tickets stays", async ({ page }) => {
  await page.goto("/products/PDF/releases");
  const versions = page.getByRole("list", { name: "Versions" });

  await page.getByRole("textbox", { name: "Number of a new version" }).fill("Later");
  await page.getByRole("button", { name: "Add version" }).click();
  await expect(page.getByText("A version is a number, such as 0.2.0.")).toBeVisible();
  await page.getByRole("textbox", { name: "Number of a new version" }).fill("1.0.0");
  await page.getByRole("button", { name: "Add version" }).click();
  await expect(versions.getByRole("textbox", { name: "Number of version 1.0.0" })).toBeVisible();

  const number = versions.getByRole("textbox", { name: "Number of version 1.0.0" });
  await number.fill("2.0.0");
  await number.press("Enter");
  const words = versions.getByRole("textbox", { name: "What version 2.0.0 brings" });
  await words.fill("Everything by hand");
  await words.press("Enter");
  await page.reload();
  await expect(words).toHaveValue("Everything by hand");

  await versions.getByRole("button", { name: "Remove version 2.0.0" }).click();
  await expect(words).toHaveCount(0);
  await versions.getByRole("button", { name: "Remove version 0.3.0" }).click();
  await expect(page.getByText("0.3.0 still has tickets.")).toBeVisible();
  await expect(versions.getByRole("textbox", { name: "Number of version 0.3.0" })).toBeVisible();
  // A finished one keeps its number.
  await expect(versions.getByRole("textbox", { name: "Number of version 0.2.0" })).toHaveCount(0);
});

test("a ticket is planned only into a version that is not finished", async ({ page }) => {
  await page.goto("/ticket/PDF-8");
  await page.getByRole("combobox", { name: "Version" }).click();
  await expect(page.getByRole("option", { name: "0.3.0" })).toHaveCount(1);
  await expect(page.getByRole("option", { name: "0.2.0" })).toHaveCount(0);
});
