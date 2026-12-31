import { expect, test } from "@playwright/test";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset");
});

test("a key is saved and removed in the settings and never shown again", async ({ page }) => {
  // Put together here, so that no search for secrets reads them as keys.
  const [first, second] = [["made", "up", "first"].join("-"), ["made", "up", "second"].join("-")];
  const answers: Promise<string>[] = [];
  page.on("response", (r) => {
    if (r.url().includes("/api/v1/products")) answers.push(r.text().catch(() => ""));
  });
  await page.goto("/products/BOOK/how-it-runs");
  const row = (name: string) => page.getByRole("listitem").filter({ has: page.getByText(name, { exact: true }) });
  const saved = row("HARDCOVER_API_KEY");
  const missing = row("ISBNDB_API_KEY");
  await expect(saved.getByText("Saved", { exact: true })).toBeVisible();
  await expect(saved).toContainText("It is free");
  await expect(missing.getByText("Missing", { exact: true })).toBeVisible();
  await expect(missing).toContainText("costs money");

  const box = page.getByLabel("Key for ISBNDB_API_KEY");
  await expect(box).toHaveAttribute("type", "password");
  await expect(box).toHaveAttribute("autocomplete", "new-password");
  await box.fill("   ");
  await page.getByRole("button", { name: "Save ISBNDB_API_KEY" }).click();
  await expect(page.locator(".toast")).toContainText("Paste the key first.");
  await box.fill(first);
  await page.getByRole("button", { name: "Save ISBNDB_API_KEY" }).click();
  await expect(missing.getByText("Saved", { exact: true })).toBeVisible();
  await expect(box).toHaveValue("");

  await box.fill(second);
  await page.getByRole("button", { name: "Replace ISBNDB_API_KEY" }).click();
  await expect(box).toHaveValue("");
  await page.reload();
  await expect(missing.getByText("Saved", { exact: true })).toBeVisible();
  await expect(box).toHaveValue("");
  for (const key of [first, second]) {
    expect(await page.content()).not.toContain(key);
    for (const text of await Promise.all(answers)) expect(text).not.toContain(key);
  }

  // Held, as for every delete.
  const remove = missing.getByRole("button", { name: "Remove ISBNDB_API_KEY" });
  await remove.focus();
  await page.keyboard.down("Enter");
  await expect(missing.getByText("Missing", { exact: true })).toBeVisible();
  await page.keyboard.up("Enter");
  await expect(remove).toHaveCount(0);
});
