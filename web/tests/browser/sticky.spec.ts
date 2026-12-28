import { type APIRequestContext, expect, type Locator, type Page, test } from "@playwright/test";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

/** Many tickets, some of them in a milestone's product, so that list, board and timeline are long. */
async function fill(request: APIRequestContext): Promise<void> {
  for (let n = 1; n <= 40; n++) await request.post("/api/v1/tickets", { data: { product: "PDF", title: `Ticket number ${n}`, type: "task" } });
}

const toEnd = (page: Page) => page.evaluate(() => scrollTo({ top: document.documentElement.scrollHeight, behavior: "instant" }));
const scrolled = (page: Page) => page.evaluate(() => scrollY);
const box = async (at: Locator) => (await at.boundingBox()) ?? { x: 0, y: -1, width: 0, height: 0 };
/** Whether nothing lies over the middle of it. */
const onTop = (at: Locator) =>
  at.evaluate((e) => {
    const r = e.getBoundingClientRect();
    const found = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    return found !== null && (e.contains(found) || found.contains(e));
  });
/** The end of what stays at the top: the bar and the line under it. */
const covered = (page: Page) =>
  page.evaluate(() =>
    Math.max(
      ...[...document.querySelectorAll(".top-bar, .top-under")]
        .filter((e) => getComputedStyle(e).position === "sticky")
        .map((e) => e.getBoundingClientRect().bottom),
    ),
  );

test("A browser test opens each page with much in it, scrolls to its end, and finds the top bar and where one is still in sight.", async ({
  page,
  request,
}) => {
  await fill(request);
  await page.setViewportSize({ width: 1280, height: 520 });
  const bar = page.locator(".top-bar");
  const under = page.locator(".top-under");
  const filters = under.getByRole("search");
  const pages: [string, Locator[]][] = [
    ["/", []],
    ["/plan/2", []],
    ["/board?product=PDF", [filters]],
    ["/list", [filters, page.locator(".tickets thead")]],
    ["/timeline", [filters, page.locator(".time-head").last()]],
    ["/ticket/PDF-8", []],
    ["/reports?product=PDF", []],
    ["/products/PDF", [under.getByRole("navigation", { name: "Parts of PDF Binder" })]],
    ["/products/PDF/how-it-runs", [under.getByRole("navigation", { name: "Parts of PDF Binder" })]],
    ["/settings/look", [page.getByRole("navigation", { name: "Settings" })]],
  ];
  for (const [address, where] of pages) {
    await page.goto(address);
    await expect(page.locator("main")).toBeVisible();
    await expect(page.locator(".skeleton")).toHaveCount(0);
    for (const part of where) await expect(part, address).toBeVisible();
    await toEnd(page);
    for (const part of [bar, ...where]) {
      await expect(part, address).toBeInViewport({ ratio: 1 });
      await expect.poll(() => onTop(part), { message: address }).toBe(true);
    }
    if ((await scrolled(page)) > 0) await expect(bar).toHaveAttribute("data-moved", "");
  }

  // What the keyboard goes to is not left under what stays.
  await page.goto("/list");
  const rows = page.locator(".tickets tbody tr");
  await expect(rows.nth(30)).toBeAttached();
  await toEnd(page);
  const link = rows.nth(5).getByRole("link");
  await link.focus();
  await expect
    .poll(async () => (await box(link)).y)
    .toBeGreaterThanOrEqual((await box(page.locator(".tickets thead"))).y + (await box(page.locator(".tickets thead"))).height - 1);

  // A narrow or a low window keeps the bar alone.
  for (const size of [
    { width: 390, height: 740 },
    { width: 1280, height: 420 },
  ]) {
    await page.setViewportSize(size);
    for (const address of ["/list", "/timeline", "/products/PDF/how-it-runs", "/settings/look"]) {
      await page.goto(address);
      await expect(page.locator(".skeleton")).toHaveCount(0);
      await expect(page.locator("main")).toBeVisible();
      await toEnd(page);
      await expect(bar, address).toBeInViewport({ ratio: 1 });
      expect(await covered(page), address).toBeLessThanOrEqual((await box(bar)).height + 1);
      if ((await scrolled(page)) > size.height) await expect(under.first(), address).not.toBeInViewport();
    }
  }
});

test('"Back to top" appears after one window height, goes to the top, moves the keyboard there and is gone again.', async ({ page, request }) => {
  await fill(request);
  for (let n = 1; n <= 15; n++) await request.post("/api/v1/tickets/PDF-4/comments", { data: { body: `Comment number ${n}` } });
  const button = page.getByRole("button", { name: "Back to top" });
  for (const size of [
    { width: 1280, height: 600 },
    { width: 390, height: 700 },
  ]) {
    await page.setViewportSize(size);
    await page.goto("/list");
    await expect(page.locator(".tickets tbody tr").nth(30)).toBeAttached();
    await expect(button).toBeHidden();
    await page.evaluate((y) => scrollTo({ top: y, behavior: "instant" }), size.height / 2);
    await expect(button).toBeHidden();
    await toEnd(page);
    await expect(button).toBeVisible();
    // Above the status line, and not over the last row.
    const status = await box(page.locator(".status-line"));
    await expect.poll(async () => (await box(button)).y + (await box(button)).height).toBeLessThanOrEqual(status.y + 1);
    const last = await box(page.locator(".tickets tbody tr").last());
    expect((await box(button)).y).toBeGreaterThanOrEqual(last.y + last.height);
    await button.click();
    await expect.poll(() => scrolled(page)).toBe(0);
    await expect(page.locator(".top-bar")).toBeFocused();
    await expect(button).toBeHidden();
  }

  // An open ticket's own panel lies over a page that is scrolled down: the only button is the panel's own, also on a
  // window the panel covers less than half of.
  const panel = page.getByRole("complementary");
  const own = panel.getByRole("button", { name: "Back to top" });
  for (const width of [1920, 1280, 1024]) {
    await page.setViewportSize({ width, height: 600 });
    await page.goto("/list");
    await expect(page.locator(".tickets tbody tr").nth(30)).toBeAttached();
    await toEnd(page);
    await expect(button).toBeVisible();
    const place = await scrolled(page);
    for (const ticket of ["new", "PDF-4"]) {
      // Without loading the page again, which would start it at its top.
      await page.evaluate((key) => {
        history.pushState(null, "", `/list?ticket=${key}`);
        dispatchEvent(new PopStateEvent("popstate"));
      }, ticket);
      await expect(panel).toBeVisible();
      await expect(button, ticket).toBeHidden();
    }
    await expect(panel.getByText("Comment number 15")).toBeAttached();
    await panel.evaluate((e) => e.scrollTo({ top: e.scrollHeight, behavior: "instant" }));
    await expect(own).toBeVisible();
    await expect(button).toHaveCount(1);
    await own.click();
    await expect.poll(() => panel.evaluate((e) => e.scrollTop)).toBe(0);
    await expect(panel).toBeFocused();
    await expect(button).toBeHidden();
    expect(await scrolled(page)).toBe(place);
    // Closed again, the page has its button back.
    await panel.getByRole("link", { name: "Close" }).click();
    await expect(button).toBeVisible();
  }
});

// Cards that lie unseen behind the panel do not move its button aside, nor leave it no place on a phone.
test("The open ticket's way back to the top is at the same place over the board as over the list.", async ({ page, request }) => {
  await fill(request);
  for (let n = 1; n <= 40; n++) await request.post("/api/v1/tickets/PDF-4/comments", { data: { body: `Comment number ${n}` } });
  const panel = page.getByRole("complementary");
  const own = panel.getByRole("button", { name: "Back to top" });
  for (const size of [
    { width: 390, height: 844 },
    { width: 700, height: 800 },
    { width: 1024, height: 800 },
    { width: 1440, height: 900 },
  ]) {
    await page.setViewportSize(size);
    const seen: { x: number; y: number }[][] = [];
    for (const [address, rows] of [
      ["/list?product=PDF", ".tickets tbody tr"],
      ["/board?product=PDF&column=todo", ".ticket-card"],
    ] as const) {
      await page.goto(`${address}&ticket=PDF-4`);
      await expect(panel.getByText("Comment number 40")).toBeAttached();
      await expect(page.locator(rows).nth(30)).toBeAttached();
      await expect(own).toBeHidden();
      const places: { x: number; y: number }[] = [];
      for (const part of [0.6, 0.8, 1]) {
        await panel.evaluate((e, to) => e.scrollTo({ top: (e.scrollHeight - e.clientHeight) * to, behavior: "instant" }), part);
        await expect(own, `${address} ${size.width} ${part}`).toBeVisible();
        await expect.poll(() => onTop(own)).toBe(true);
        const { x, y } = await box(own);
        places.push({ x, y });
      }
      seen.push(places);
      await own.click();
      await expect.poll(() => panel.evaluate((e) => e.scrollTop)).toBe(0);
      await expect(own).toBeHidden();
    }
    expect(seen[1], String(size.width)).toEqual(seen[0]);
  }
});
