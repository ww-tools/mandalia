import { type APIRequestContext, expect, type Locator, type Page, test } from "@playwright/test";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

const NAMES = ["Backlog", "To do", "In progress", "In review", "Needs you", "Done"];
/** A column by its name, which on a wide screen ends in how many tickets it holds. */
const column = (page: Page, name: string) => page.getByRole("region", { name: new RegExp(`^${name}( \\d+)?$`) });
const top = (box: Locator) => box.evaluate((e) => e.scrollTop);

/** Puts `count` more tickets of PDF Binder into one column. */
async function fill(request: APIRequestContext, status: string, count: number): Promise<void> {
  for (let n = 1; n <= count; n++) {
    const added = await request.post("/api/v1/tickets", { data: { product: "PDF", title: `Ticket number ${n}`, type: "task" } });
    const { key } = (await added.json()) as { key: string };
    await request.post("/test/ticket", { data: { key, part: { status, rank: 1000 + n } } });
  }
}

const places = (page: Page) =>
  page.evaluate(() => ({
    page: scrollY,
    columns: [...document.querySelectorAll(".column")].map((c) => [c.getBoundingClientRect().top, c.querySelector(".column-body")?.scrollTop]),
  }));

test("A browser test fills one column with 60 tickets, scrolls it to its end, and finds the page and every other column where they were, with all column names in sight.", async ({
  page,
  request,
}) => {
  await fill(request, "todo", 60);
  await page.goto("/board?product=PDF");
  const todo = column(page, "To do");
  await expect(todo.getByRole("link", { name: "Ticket number 60", exact: true })).toBeAttached();
  const before = await places(page);
  // Each name says how many tickets its column holds.
  const headings = await Promise.all(NAMES.map(async (name) => `${name} ${await column(page, name).locator("[data-key]").count()}`));
  await expect(page.locator(".column > h3")).toHaveText(headings);
  await todo.hover();
  await expect
    .poll(async () => {
      await page.mouse.wheel(0, 4000);
      return todo.evaluate((e) => e.scrollHeight - e.clientHeight - e.scrollTop);
    })
    .toBeLessThan(2);
  await expect(todo.getByRole("link", { name: "Ticket number 60", exact: true })).toBeInViewport();
  // One more push at the end must not move the page either.
  await page.mouse.wheel(0, 4000);
  const after = await places(page);
  expect(after.page).toBe(0);
  expect(after.columns.filter((_, i) => i !== 1)).toEqual(before.columns.filter((_, i) => i !== 1));
  expect(await page.evaluate(() => document.documentElement.scrollHeight - innerHeight)).toBe(0);
  await expect(page.locator(".column > h3")).toHaveText(headings);
  for (const heading of await page.locator(".column > h3").all()) await expect(heading).toBeInViewport({ ratio: 1 });
});

test("A browser test drags a card to the bottom edge of a full column and the column scrolls.", async ({ page, request }) => {
  await fill(request, "todo", 40);
  await page.goto("/board?product=PDF");
  const todo = column(page, "To do");
  await expect(todo.getByRole("link", { name: "Ticket number 40", exact: true })).toBeAttached();
  const box = await todo.boundingBox();
  const card = await column(page, "Backlog").locator("[data-key]").first().boundingBox();
  if (!box || !card) throw new Error("not on screen");
  const x = box.x + box.width / 2;
  // The browser itself scrolls what a card is held over; nothing of mandalia's does.
  const hold = async (y: number) => {
    // The browser asks again only while the pointer is over the page; a real one does so all the time.
    await page.mouse.move(x, y);
    await page.mouse.move(x + 1, y);
  };
  await page.mouse.move(card.x + 30, card.y + 20);
  await page.mouse.down();
  await hold(box.y + box.height / 2);
  expect(await top(todo)).toBe(0);
  await expect
    .poll(async () => {
      await hold(box.y + box.height - 8);
      return top(todo);
    })
    .toBeGreaterThan(200);
  await expect
    .poll(async () => {
      await hold(box.y + 8);
      return top(todo);
    })
    .toBe(0);
  await page.mouse.up();
});

test("a column keeps its place over a refresh, an open ticket and another page", async ({ page, request }) => {
  await fill(request, "todo", 40);
  await page.goto("/board?product=PDF");
  const todo = column(page, "To do");
  await expect(todo.getByRole("link", { name: "Ticket number 40", exact: true })).toBeAttached();
  await todo.evaluate((e) => e.scrollTo(0, 700));
  // What is being read stays where it is, also when a card above it changes.
  const read = todo.getByRole("link", { name: "Ticket number 8", exact: true });
  const at = (await read.boundingBox())?.y;
  await request.post("/test/ticket", { data: { key: "PDF-12", part: { title: "Changed meanwhile" } } });
  await expect(todo.getByText("Changed meanwhile")).toBeAttached();
  expect((await read.boundingBox())?.y).toBeCloseTo(at ?? 0, 0);
  await read.click();
  await expect(page.getByRole("complementary")).toBeVisible();
  const open = await top(todo);
  await page.getByRole("complementary").getByRole("link", { name: "Close" }).click();
  expect(await top(todo)).toBe(open);
  const pages = page.getByRole("navigation", { name: "Pages of mandalia" });
  await pages.getByRole("link", { name: "List" }).click();
  await expect(page.getByRole("table")).toBeVisible();
  await pages.getByRole("link", { name: "Board" }).click();
  await expect.poll(() => top(todo)).toBe(open);
});

test("on a phone the tabs and the column's name stay in sight, and each column keeps its place", async ({ page, request }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fill(request, "todo", 40);
  await fill(request, "backlog", 40);
  await page.goto("/board?product=PDF&column=todo");
  const last = column(page, "To do").getByRole("link", { name: "Ticket number 40", exact: true });
  await expect(last).toBeAttached();
  await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
  await expect(last).toBeInViewport();
  const tab = (name: string) => page.getByRole("navigation", { name: "Columns" }).getByRole("link", { name: new RegExp(`^${name} `) });
  for (const name of ["Backlog", "Done"]) await expect(tab(name)).toBeInViewport({ ratio: 1 });
  const heading = page.getByRole("heading", { level: 3, name: "To do" });
  const ways = await page.getByRole("navigation", { name: "Columns" }).boundingBox();
  const name = await heading.boundingBox();
  expect(name?.y).toBeGreaterThanOrEqual((ways?.y ?? 0) + (ways?.height ?? 0) - 1);
  await expect(heading).toBeInViewport({ ratio: 1 });

  const was = await page.evaluate(() => scrollY);
  // Not click(): that first scrolls to a tab that sticks, at times by a pixel, and `was` would no longer be the place.
  await tab("Backlog").dispatchEvent("click");
  // Never read, so it begins at its start.
  await expect(column(page, "Backlog").locator("[data-key]").first()).toBeInViewport();
  await tab("To do").dispatchEvent("click");
  await expect.poll(() => page.evaluate(() => scrollY)).toBe(was);
});

test("the keyboard scrolls a column, and what is above the board leaves it half of the window", async ({ page, request }) => {
  await fill(request, "todo", 40);
  await request.post("/test/state", { data: { takes_turns: 2 } });
  await page.setViewportSize({ width: 800, height: 420 });
  await page.goto("/board?product=PDF");
  const todo = column(page, "To do");
  await expect(todo.getByRole("link", { name: "Ticket number 40", exact: true })).toBeAttached();
  await expect(page.getByText("so they take turns")).toBeVisible();
  const board = await page.locator(".board").boundingBox();
  expect(board?.height).toBeGreaterThanOrEqual(210);
  // A soft edge only where more cards are: none on a column that holds all of its own.
  const edges = (box: Locator) =>
    box.evaluate((e) => [getComputedStyle(e).borderTopColor, getComputedStyle(e).borderBottomColor].map((c) => !/, 0\)$/.test(c)));
  await expect.poll(() => edges(todo)).toEqual([false, true]);
  await todo.focus();
  await page.keyboard.press("End");
  await expect.poll(() => top(todo)).toBeGreaterThan(500);
  // End again each time: the content can grow after the first, and the column then stands just short of its end.
  await expect.poll(async () => (await page.keyboard.press("End"), edges(todo))).toEqual([true, false]);
  await todo.getByRole("link", { name: "Ticket number 1", exact: true }).focus();
  await expect(todo.getByRole("link", { name: "Ticket number 1", exact: true })).toBeInViewport();
  // With room for all of its cards, a column has no edge.
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect.poll(() => edges(column(page, "Needs you"))).toEqual([false, false]);
});
