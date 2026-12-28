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
});

test("A browser test opens a version that is out and finds what is new and its tickets, and moves an open ticket from one coming version to the next.", async ({
  page,
}) => {
  await page.goto("/products/PDF/releases");
  const out = page.getByRole("region", { name: "In use" }).getByRole("listitem", { name: "Version 0.2.0" });
  await out.getByRole("link", { name: "0.2.0", exact: true }).click();
  await expect(out.getByRole("region", { name: "New in 0.2.0" })).toContainText("A file that cannot be read is named, with what to do.");
  await expect(out.getByRole("list", { name: "Done" }).getByRole("link", { name: "Say it plainly when a file is damaged" })).toBeVisible();

  const coming = page.getByRole("region", { name: "To come" });
  const from = coming.getByRole("listitem", { name: "Version 0.3.0" });
  const to = coming.getByRole("listitem", { name: "Version 0.4.0" });
  await from.getByRole("link", { name: "0.3.0", exact: true }).click();
  await from.getByRole("checkbox", { name: "Choose PDF-12" }).click();
  await from.getByRole("checkbox", { name: "Choose PDF-14" }).click();
  await from.getByRole("combobox", { name: "Move to" }).selectOption({ label: "0.4.0" });
  await from.getByRole("button", { name: "Move 2 tickets" }).click();
  await expect(from.getByRole("checkbox", { name: "Choose PDF-12" })).toHaveCount(0);
  await to.getByRole("link", { name: "0.4.0", exact: true }).click();
  await expect(to.getByRole("checkbox", { name: "Choose PDF-12" })).toBeVisible();
  await expect(to.getByRole("checkbox", { name: "Choose PDF-14" })).toBeVisible();
});

test("A version that is out refuses another ticket and says why.", async ({ page, request }) => {
  await page.goto("/products/PDF/releases");
  const out = page.getByRole("listitem", { name: "Version 0.2.0" });
  await out.getByRole("link", { name: "0.2.0", exact: true }).click();
  await expect(out).toContainText("0.2.0 is out, so it takes no more tickets.");
  await expect(out.getByRole("combobox", { name: "Move to" })).toHaveCount(0);
  await expect(out.getByRole("checkbox")).toHaveCount(0);
  const refused = await request.patch("/api/v1/tickets/PDF-12", { data: { release_id: 2 } });
  expect(refused.status()).toBe(409);
  expect(await refused.text()).toContain("0.2.0 is out, so it takes no more tickets. A change for it goes into a version to come.");
  // A ticket cannot be put into it from its own side either.
  await page.goto("/ticket/PDF-8");
  await page.getByRole("combobox", { name: "Version" }).click();
  await expect(page.getByRole("option", { name: "0.3.0" })).toHaveCount(1);
  await expect(page.getByRole("option", { name: "0.2.0" })).toHaveCount(0);
});

test("the next version says what is left and what holds it up", async ({ page }) => {
  await page.goto("/products/PDF/releases");
  const next = page.getByRole("listitem", { name: "Version 0.3.0" });
  await expect(next).toContainText("Next");
  await expect(next).toContainText("Being built");
  await expect(next).toContainText("Expected");
  await expect(next).toContainText("Left:");
  await expect(page.getByRole("listitem", { name: "Version 0.4.0" })).toContainText("Planned");
  await next.getByRole("link", { name: "0.3.0", exact: true }).click();
  const holds = next.getByRole("list", { name: "What holds it up" });
  await expect(holds).toContainText("PDF-10 needs you");
  await expect(holds).toContainText("PDF-11 waits for PDF-8");
  // A ticket opens beside the version, and stays on reload.
  await next.getByRole("link", { name: "PDF-10" }).click();
  await expect(page).toHaveURL(/open=3&ticket=PDF-10/);
  await page.reload();
  await expect(page.getByRole("complementary").getByRole("textbox", { name: "Title" })).toBeVisible();
});

test("a version to come is added, renamed, described, dated and removed, and one with tickets stays", async ({ page }) => {
  await page.goto("/products/PDF/releases");
  await page.getByRole("textbox", { name: "Number of a new version" }).fill("Later");
  await page.getByRole("button", { name: "Add version" }).click();
  await expect(page.getByText("A version is a number, such as 0.2.0.")).toBeVisible();
  await page.getByRole("textbox", { name: "Number of a new version" }).fill("1.0.0");
  await page.getByRole("button", { name: "Add version" }).click();

  // It is open at once.
  const number = page.getByRole("textbox", { name: "Number of version 1.0.0" });
  await number.fill("2.0.0");
  await number.press("Enter");
  const words = page.getByRole("textbox", { name: "What version 2.0.0 brings" });
  await words.fill("Everything by hand");
  await words.press("Enter");
  const day = page.getByLabel("Expected day");
  await day.fill("2031-05-04");
  await day.press("Enter");
  await page.reload();
  await expect(words).toHaveValue("Everything by hand");
  await expect(day).toHaveValue("2031-05-04");
  await expect(page.getByRole("listitem", { name: "Version 2.0.0" })).toContainText("2031");

  const remove = page.getByRole("button", { name: "Remove 2.0.0" });
  await remove.click({ delay: 1500 });
  await expect(words).toHaveCount(0);
  // One with tickets cannot be removed, and one that is out has nothing to change.
  await page.getByRole("link", { name: "0.3.0", exact: true }).click();
  await expect(page.getByRole("textbox", { name: "Number of version 0.3.0" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Remove 0.3.0" })).toHaveCount(0);
  await page.getByRole("link", { name: "0.2.0", exact: true }).click();
  await expect(page.getByRole("textbox", { name: "Number of version 0.2.0" })).toHaveCount(0);
});

test("a ticket, the board's filter and the timeline name the version and lead to it", async ({ page }) => {
  await page.goto("/ticket/PDF-8");
  await page.getByRole("link", { name: "About 0.3.0" }).click();
  await expect(page.getByRole("textbox", { name: "Number of version 0.3.0" })).toBeVisible();

  await page.goto("/board?product=PDF");
  await page.getByRole("combobox", { name: "Version" }).selectOption({ label: "0.2.0" });
  await expect(page.getByRole("link", { name: "Say it plainly when a file is damaged" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Turn pages that lie on their side" })).toHaveCount(0);
  await page.getByRole("link", { name: "About 0.2.0" }).click();
  await expect(page.getByRole("region", { name: "New in 0.2.0" })).toBeVisible();

  await page.goto("/timeline?product=PDF");
  await page.getByRole("link", { name: "Version 0.3.0" }).first().click();
  await expect(page.getByRole("textbox", { name: "Number of version 0.3.0" })).toBeVisible();
});

test("a version leads to where it is seen outside, and mandalia's list to its download page", async ({ page, request }) => {
  const now = new Date().toISOString();
  await request.post("/test/detail", {
    data: {
      key: "PDF",
      part: {
        version_pages: { download: "https://github.com/ww-tools/mandalia/releases/latest", github: { 2: "https://github.com/me/pdf/tree/v0.2.0" } },
        events: [{ id: 1, product_id: 1, ticket_id: null, kind: "product.published", actor: "mandalia", payload: {}, at: now }],
      },
    },
  });
  await request.post("/test/artifact", { data: { key: "PDF" } });
  await page.goto("/products/PDF/releases?open=2");
  await expect(page.getByRole("link", { name: "Download mandalia" })).toHaveAttribute("href", /releases\/latest$/);
  await expect(page.getByRole("link", { name: "0.2.0 on GitHub" })).toHaveAttribute("href", /tree\/v0\.2\.0$/);
  await expect(page.getByRole("link", { name: "Published page" })).toHaveAttribute("href", /^https:/);
});
