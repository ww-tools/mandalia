import { expect, test } from "@playwright/test";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

test("A check shows when it looked, what it found and its ticket, can be switched off, and is started again.", async ({ page }) => {
  await page.goto("/products/BOOK/how-it-runs");
  const row = (name: string) => page.getByRole("listitem").filter({ hasText: name });
  const summaries = row("without a summary");
  await expect(summaries).toContainText("Last looked");
  await expect(summaries).toContainText("Found 12 items waiting. Left out for their characters or length: 1.");
  await expect(summaries.getByRole("link", { name: "BOOK-9" })).toHaveAttribute("href", "/ticket/BOOK-9");
  await summaries.getByRole("button", { name: "Turn Look for books without a summary off" }).click();
  await expect(summaries).toContainText("Off");
  await expect(summaries.getByRole("button", { name: "Turn Look for books without a summary on" })).toBeVisible();

  const covers = row("without a cover");
  await expect(covers).toContainText("It stopped filing tickets: finished ones left the same items waiting.");
  await covers.getByRole("button", { name: "Start Look for books without a cover again" }).click();
  await expect(covers).not.toContainText("It stopped filing tickets");
  await expect(covers.getByRole("button", { name: /again/ })).toHaveCount(0);
  // A timed job that files nothing says nothing of tickets.
  await expect(row("Remind everyone to vote")).not.toContainText("ticket");
});
