import { expect, test } from "@playwright/test";

const OWN = { condition: "Opening the board with 5,000 tickets", before: 2.1, after: 0.3, unit: "seconds", variation: 0.1 };

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

test("a finished ticket from a performance hunt says how long it took before and takes now", async ({ page, request }) => {
  await request.post("/test/measured", { data: { key: "PDF-1", measured: { conditions: [OWN], risk: "low", why_risk: "One query changes." } } });
  await page.goto("/ticket/PDF-1");
  await expect(page.getByText("Opening the board with 5,000 tickets takes 0.3 seconds. It took 2.1.")).toBeVisible();
  // Nothing is faster yet, or at all, while the ticket is not done or was dropped.
  await request.post("/test/ticket", {
    data: { key: "PDF-1", part: { resolution: "dropped", merged_commit: null, plain_summary: "Measured, and it did not make it faster." } },
  });
  await page.reload();
  await expect(page.getByText("Measured, and it did not make it faster.")).toBeVisible();
  await expect(page.getByText("It took 2.1.")).toHaveCount(0);
});
