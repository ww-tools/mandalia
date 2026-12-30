import { expect, type Page, test } from "@playwright/test";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

const open = async (page: Page, key: string): Promise<void> => {
  await page.goto(`/products/${key}/how-it-runs`);
  await page.getByRole("button", { name: "Rename" }).click();
};

test("Renaming says in plain words what changes and what stays.", async ({ page }) => {
  await open(page, "PDF");
  await page.getByRole("textbox", { name: "Name of the product" }).fill("Paper Binder");
  await page.getByRole("button", { name: "Continue" }).click();
  const asked = page.getByRole("dialog");
  await expect(asked.getByRole("heading", { name: "What changes" })).toBeVisible();
  await expect(asked).toContainText("Its address becomes paper-binder.localhost:");
  await expect(asked).toContainText("goes on leading to it");
  await expect(asked.getByRole("heading", { name: "What stays" })).toBeVisible();
  await expect(asked).toContainText("Its tickets, saved data and pictures.");
  await expect(asked).toContainText("at the new one it starts without them");
  // Nothing is done before the yes.
  await asked.getByRole("button", { name: "Cancel" }).click();
  await expect(asked).toBeHidden();
  await page.reload();
  await expect(page.getByText("Paper Binder")).toHaveCount(0);

  await page.getByRole("button", { name: "Rename" }).click();
  await page.getByRole("textbox", { name: "Name of the product" }).fill("Paper Binder");
  await page.getByRole("button", { name: "Continue" }).click();
  await asked.getByRole("button", { name: "Rename" }).click();
  await expect(page.getByRole("heading", { name: "Paper Binder", exact: true })).toBeVisible();
  await expect(page.getByText("Its address is still")).toHaveCount(0);
});

test("A name that another product has keeps the address, and the person is told.", async ({ page }) => {
  await page.goto("/products/PDF");
  const other = await page.evaluate(async () => {
    const state = (await (await fetch("/api/v1/state")).json()) as { products: { key: string; name: string }[] };
    return state.products.find((p) => p.key === "BOOK")?.name ?? "";
  });
  await open(page, "PDF");
  await page.getByRole("textbox", { name: "Name of the product" }).fill(other);
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("dialog")).toContainText("is or was another product’s.");
});
