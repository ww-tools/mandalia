import { expect, type Page, test } from "@playwright/test";

test.describe.configure({ mode: "parallel" });
test.beforeEach(async ({ request }) => {
  await request.post("/test/reset");
});

const part = (page: Page, title: string) => page.locator("section", { has: page.getByRole("heading", { name: title }) });

test("A browser test points at a day, sees its tickets and opens them in the list.", async ({ page }) => {
  await page.goto("/reports?product=PDF");
  const done = part(page, "What was finished");
  // Under a finger a day is no link: it is too narrow to be one.
  const day = done.locator('.day[aria-label$="1 ticket finished"]').last();
  await day.hover();
  await expect(done.getByRole("link", { name: "PDF-6 Save the finished file to the Documents folder" })).toBeVisible();
  await day.click();
  await expect(page).toHaveURL(/\/list\?product=PDF&only=PDF-6&finished=/);
  await expect(page.locator("tbody tr")).toHaveCount(1);
  await expect(page.getByRole("link", { name: "Save the finished file to the Documents folder" })).toBeVisible();
  await page.getByRole("link", { name: /^Finished .*, show all$/ }).click();
  await expect(page.locator("tbody tr").nth(5)).toBeVisible();
});

test("on a touch screen the first press on a day shows its tickets and the second opens them", async ({ browser, baseURL }) => {
  const context = await browser.newContext({ hasTouch: true, viewport: { width: 390, height: 800 }, ...(baseURL === undefined ? {} : { baseURL }) });
  const page = await context.newPage();
  await page.goto("/reports?product=PDF");
  const done = part(page, "What was finished");
  // Under a finger a day is no link: it is too narrow to be one.
  const day = done.locator('.day[aria-label$="1 ticket finished"]').last();
  await day.tap();
  await expect(done.getByRole("link", { name: "Open it in the list" })).toBeVisible();
  await expect(page).toHaveURL(/\/reports/);
  await day.tap();
  await expect(page).toHaveURL(/\/list\?product=PDF&only=PDF-6/);
  await context.close();
});

test("a product of three days is shown by the hour, one of three months by the week", async ({ page, request }) => {
  await request.post("/test/history", { data: { key: "BOOK", days: 3 } });
  await request.post("/test/history", { data: { key: "PDF", days: 92, more: 45 } });
  await page.goto("/reports?product=BOOK");
  const over = part(page, "Work over time");
  await over.getByText("Show as a table").click();
  await expect(over.locator("tbody tr").nth(40)).toBeVisible();
  await page.goto("/reports?product=PDF");
  await over.getByText("Show as a table").click();
  await expect(over.locator("tbody td").first()).toHaveText(/^Week of /);
  await expect(page.locator(".answers")).toContainText("about");
});

test("every dot and every row leads to its place", async ({ page }) => {
  await page.goto("/reports?product=PDF");
  await part(page, "How long a ticket takes")
    .getByRole("link", { name: /^PDF-4 / })
    .focus();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/ticket\/PDF-4$/);
  await page.goBack();
  await part(page, "Where the work is")
    .getByRole("link", { name: /Saving/ })
    .click();
  await expect(page).toHaveURL(/\/products\/PDF\/areas$/);
});

test("all products are a choice and are compared, and one with nothing finished says so", async ({ page, request }) => {
  await page.goto("/reports");
  await expect(page.getByRole("heading", { name: "The products side by side" })).toBeVisible();
  await part(page, "The products side by side")
    .getByRole("link", { name: /Book Club Votes/ })
    .click();
  await expect(page).toHaveURL(/product=BOOK/);
  for (const key of ["BOOK-1", "BOOK-2", "BOOK-3"])
    await request.post("/test/ticket", { data: { key, part: { status: "todo", resolution: null, closed_at: null } } });
  await page.reload();
  await expect(page.locator(".answers")).toContainText("Too little to tell yet");
  await expect(part(page, "What was finished")).toContainText("Nothing was finished");
  await expect(part(page, "How long a ticket takes")).toContainText("Too little to tell yet");
});

test("each color means one thing: a bar has the color of what its words count, on every view", async ({ page }) => {
  const colorOf = (what: string, property: string) =>
    part(page, "Work over time")
      .locator(`path.of-${what}`)
      .evaluate((e, p) => getComputedStyle(e).getPropertyValue(p), property);
  const bars = (title: string) =>
    part(page, title)
      .locator(".bar-line")
      .evaluateAll((lines) =>
        lines.map((line) => {
          const bar = line.firstElementChild as HTMLElement;
          const words = line.nextElementSibling?.textContent ?? "";
          return { words, value: Number.parseInt(words, 10), color: getComputedStyle(bar).backgroundColor, width: bar.getBoundingClientRect().width };
        }),
      );
  await page.goto("/reports");
  const finished = await colorOf("finished", "fill");
  const open = await colorOf("open", "fill");
  expect(finished).not.toBe(open);
  const compared = await bars("The products side by side");
  expect(compared.filter((b) => b.words.endsWith("finished")).length).toBeGreaterThan(1);
  const most = compared.reduce((a, b) => (b.value > a.value ? b : a));
  for (const b of compared) {
    expect(b.color, b.words).toBe(b.words.endsWith("finished") ? finished : open);
    expect(Math.abs(b.width - (b.value / most.value) * most.width), b.words).toBeLessThan(1);
  }
  for (const b of await bars("Claude’s work by product")) expect([finished, open]).not.toContain(b.color);

  await page.goto("/reports?product=PDF");
  await expect(part(page, "Where the work is").locator(".bar-line").first()).toBeVisible();
  const where = await bars("Where the work is");
  expect(where.length).toBeGreaterThan(1);
  for (const b of where) expect(b.color, b.words).toBe(open);
  const [passed, ...stops] = await bars("What stops tickets");
  expect(passed?.color).toBe(finished);
  expect(stops.length).toBeGreaterThan(0);
  for (const b of stops) {
    expect([finished, open]).not.toContain(b.color);
    expect(Math.abs(b.width / b.value - (passed?.width ?? 0) / (passed?.value ?? 1)), b.words).toBeLessThan(1);
  }
});

test("an answer in words overlaps neither its title nor its sentence, in narrow columns and large text", async ({ page, request }) => {
  await request.post("/test/history", { data: { key: "PDF", days: 92, more: 45 } });
  for (const [width, size] of [
    [961, "regular"],
    [1280, "regular"],
    [768, "largest"],
  ] as const) {
    await request.post("/test/state", { data: { settings: { text_size: size } } });
    await page.setViewportSize({ width, height: 900 });
    await page.goto("/reports?product=PDF");
    await expect(page.locator("html")).toHaveAttribute("data-size", size);
    const last = page.locator(".answers li").last();
    await expect(last).toContainText("about");
    // Each part ends above the next one; a pixel of rounding is let through.
    const edges = await last.locator("span.small, strong, span.soft").evaluateAll((parts) => parts.map((p) => p.getBoundingClientRect().toJSON()));
    expect(edges).toHaveLength(3);
    for (const [i, under] of edges.slice(1).entries()) expect(under.top, `${width} ${size}`).toBeGreaterThanOrEqual(edges[i].bottom - 1);
  }
});
