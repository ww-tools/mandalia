import { expect, type Page, test } from "@playwright/test";

test.beforeEach(async ({ page, request }) => {
  await request.post("/test/reset", { data: {} });
  await page.goto("/timeline?product=PDF");
});

const end = (page: Page) => page.getByRole("button", { name: /^Last day of Finishing touches/ });

test("A browser test moves a milestone's end and takes it back, and finds a ticket by pointing.", async ({ page }) => {
  // In weeks the whole milestone is in sight.
  await page.getByRole("radio", { name: "Weeks" }).check();
  const before = await end(page).getAttribute("aria-label");
  const box = (await end(page).boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + 90, y, { steps: 5 });
  await page.mouse.up();
  await expect(page.getByText(/Finishing touches now ends/)).toBeVisible();
  await expect(end(page)).not.toHaveAttribute("aria-label", before ?? "");
  await page.reload();
  await expect(end(page)).not.toHaveAttribute("aria-label", before ?? "");

  // By keyboard, a day, and back.
  const moved = await end(page).getAttribute("aria-label");
  await end(page).press("ArrowLeft");
  await expect(end(page)).not.toHaveAttribute("aria-label", moved ?? "");
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(end(page)).toHaveAttribute("aria-label", moved ?? "");
  await expect(page.getByRole("button", { name: "Undo" })).toHaveCount(0);

  await page.locator('[data-bar="PDF-8"]').hover();
  await expect(page.getByRole("tooltip")).toContainText(/Add page numbers to the finished file\. In progress\. Size 3\. Begun .+\. Expected/);
  // Only its own lines show, and the rest steps back.
  await expect(page.locator(".tl-waits path").first()).toBeAttached();
  await expect(page.locator('.tl-row.back[data-key="PDF-12"]')).toBeAttached();
  await page.getByRole("heading", { name: "Timeline" }).hover({ force: true });
  await page.mouse.move(5, 5);
  await expect(page.locator(".tl-waits path")).toHaveCount(0);
});

test("the timeline moves by wheel, drag and keys, goes back to today, and remembers its zoom", async ({ page }) => {
  const today = page.locator(".tl-today-word");
  const place = async (): Promise<number> => (await today.boundingBox())?.x ?? -1;
  const start = await place();
  const track = (await page.locator(".time-head .tl-track").boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };
  await page.mouse.move(track.x + 100, track.y + 10);
  await page.mouse.wheel(0, 80);
  await expect.poll(place).toBeCloseTo(start - 80, 0);
  await page.mouse.down();
  await page.mouse.move(track.x + 160, track.y + 10, { steps: 4 });
  await page.mouse.up();
  await expect.poll(place).toBeCloseTo(start - 20, 0);
  await page.getByRole("group", { name: /^Timeline/ }).press("ArrowLeft");
  await expect.poll(place).toBeGreaterThan(start);
  await page.getByRole("button", { name: "Today", exact: true }).click();
  await expect.poll(place).toBeCloseTo(start, 0);

  await page.getByRole("radio", { name: "Hours" }).check();
  await page.reload();
  await expect(page.getByRole("radio", { name: "Hours" })).toBeChecked();
});

test("finished milestones start folded, and all products are one row each until opened", async ({ page }) => {
  const finished = page.getByRole("button", { name: "Put files together" });
  await expect(finished).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("link", { name: "Read PDF files that are dropped on the page" })).toHaveCount(0);
  await finished.click();
  await expect(page.getByRole("link", { name: "Read PDF files that are dropped on the page" })).toBeVisible();

  await page.goto("/timeline");
  await expect(page.getByRole("button", { name: "Finishing touches" })).toHaveCount(0);
  await page.getByRole("button", { name: "Open PDF Binder" }).click();
  await expect(page.getByRole("button", { name: "Finishing touches" })).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByRole("button", { name: "The first vote" })).toHaveCount(0);
});
