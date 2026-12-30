import { type APIRequestContext, expect, type Locator, type Page, test } from "@playwright/test";

// Each test sets up what it needs, on the server of its worker. The long ones scroll many pages at
// many sizes: on a busy computer one took 18 of the usual 20 seconds.
test.describe.configure({ mode: "parallel", timeout: 60_000 });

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
    // No gap between the bar and the heads that stick below it, through which rows would show.
    for (const head of await page.locator(".tickets thead, .time-head").all()) expect((await box(head)).y, address).toBeLessThanOrEqual(await covered(page));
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
// A test for each size: all in one took nearly the whole time a test may take.
for (const size of [
  { width: 390, height: 844 },
  { width: 700, height: 800 },
  { width: 1024, height: 800 },
  { width: 1440, height: 900 },
]) {
  test(`The open ticket's way back to the top is at the same place over the board as over the list, ${size.width} px wide.`, async ({ page, request }) => {
    await fill(request);
    for (let n = 1; n <= 40; n++) await request.post("/api/v1/tickets/PDF-4/comments", { data: { body: `Comment number ${n}` } });
    const panel = page.getByRole("complementary");
    const own = panel.getByRole("button", { name: "Back to top" });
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
  });
}

/** 44 more tickets in one column, every fourth with a title of several lines. */
async function fillColumn(request: APIRequestContext, status = "todo"): Promise<void> {
  const long = "with a title that goes on for long enough to take three lines on a card of the board, whatever its width may be";
  for (let n = 1; n <= 44; n++) {
    const added = await request.post("/api/v1/tickets", { data: { product: "PDF", title: n % 4 === 0 ? `Card ${n} ${long}` : `Card ${n}`, type: "task" } });
    const { key } = (await added.json()) as { key: string };
    await request.post("/test/ticket", { data: { key, part: { status, rank: 1000 + n } } });
  }
}

/** About `count` places between `from` and `to`, both among them. */
const steps = (from: number, to: number, count: number): number[] =>
  Array.from({ length: count }, (_, i) => Math.round(from + ((to - from) * i) / (count - 1)));

/**
 * What can be pressed or dragged and is shown where the button is, by its words. What a box cuts off is not there. A row
 * that is a link as a whole (`.row-link`) counts only where its words are: such rows fill the width and leave no place.
 */
const under = (button: Locator) =>
  button.evaluate((self) => {
    const r = self.getBoundingClientRect();
    const pressed =
      'a[href], button, input, select, textarea, summary, label, [role="button"], [role="tab"], [draggable="true"], [data-key], .status-line, .toast';
    const found = new Set<Element>();
    for (const x of [r.left + 1, r.left + r.width / 2, r.right - 1])
      for (const y of [r.top + 1, r.top + r.height / 2, r.bottom - 1])
        for (const e of document.elementsFromPoint(x, y)) if (e !== self && !e.contains(self) && !self.contains(e) && e.matches(pressed)) found.add(e);
    for (const e of [...found].filter((link) => link.matches(".row-link a"))) {
      const words = e.getBoundingClientRect();
      if (words.right <= r.left || words.left >= r.right || words.bottom <= r.top || words.top >= r.bottom) found.delete(e);
    }
    return [...found].map((e) => `${e.tagName} ${(e.textContent ?? "").trim().slice(0, 40)}`);
  });

/** The page's button at one place of the way down: in sight and on top, and over nothing that can be pressed. */
async function there(page: Page, button: Locator, y: number, where: string): Promise<{ x: number; y: number }> {
  await page.evaluate((top) => scrollTo({ top, behavior: "instant" }), y);
  await expect(button, where).toBeVisible();
  await expect(button, where).toBeInViewport({ ratio: 1 });
  await expect.poll(() => under(button), { message: where }).toEqual([]);
  expect(await onTop(button), where).toBe(true);
  return box(button);
}

const rest = (page: Page) => page.evaluate(() => document.documentElement.scrollHeight - innerHeight);

test("On a narrow board the way back to the top is there the whole way down.", async ({ page, request }) => {
  await fillColumn(request);
  const button = page.getByRole("button", { name: "Back to top", exact: true });
  for (const size of [
    { width: 320, height: 568 },
    { width: 390, height: 844 },
    { width: 700, height: 800 },
  ]) {
    await page.setViewportSize(size);
    await page.goto("/board?product=PDF&column=todo");
    await expect(page.locator(".ticket-card").nth(43)).toBeAttached();
    await expect(button).toBeHidden();
    const end = await rest(page);
    expect(end).toBeGreaterThan(3 * size.height);
    const seen: number[] = [];
    for (const y of steps(size.height + 1, end, 11)) seen.push((await there(page, button, y, `${size.width} wide at ${y}`)).x);
    // The tabs and the column's name follow the bar without a gap through which cards would show.
    const stuck = [await box(page.locator(".top-bar")), await box(page.locator(".column-ways")), await box(page.locator(".column > h3"))];
    for (const [i, part] of stuck.slice(1).entries()) expect(part.y, String(size.width)).toBeLessThanOrEqual((stuck[i]?.y ?? 0) + (stuck[i]?.height ?? 0));
    // Always the same place beside the cards, which no card reaches.
    expect(new Set(seen).size, String(size.width)).toBe(1);
    const cards = await box(page.locator(".ticket-card").last());
    expect(seen[0], String(size.width)).toBeGreaterThanOrEqual(cards.x + cards.width);
    // Above the status line at the very end.
    const status = await box(page.locator(".status-line"));
    expect((await box(button)).y + (await box(button)).height).toBeLessThanOrEqual(status.y + 1);
    await button.click();
    await expect.poll(() => scrolled(page)).toBe(0);
    await expect(page.locator(".top-bar")).toBeFocused();
    await expect(button).toBeHidden();
  }
});

test("On a wide board each long column has its own way back to the top.", async ({ page, request }) => {
  await fillColumn(request);
  const todo = page.getByRole("region", { name: /^To do \d+$/ });
  const button = page.getByRole("button", { name: "Back to top of To do" });
  /** Every way back to the top that is shown where the column is. */
  const shown = () =>
    todo.evaluate((body) => {
      const column = body.parentElement?.getBoundingClientRect() ?? new DOMRect();
      return [...document.querySelectorAll(".to-top, .column-top > button")].filter((e) => {
        const r = e.getBoundingClientRect();
        return e.checkVisibility({ visibilityProperty: true }) && r.width > 1 && r.left < column.right && r.right > column.left;
      }).length;
    });
  for (const size of [
    { width: 701, height: 800 },
    { width: 1280, height: 800 },
    { width: 1920, height: 1080 },
    { width: 1280, height: 480 },
  ]) {
    await page.setViewportSize(size);
    await page.goto("/board?product=PDF");
    await expect(todo.locator(".ticket-card").nth(43)).toBeAttached();
    await expect(button).toBeHidden();
    const { height, end } = await todo.evaluate((e) => ({ height: e.clientHeight, end: e.scrollHeight - e.clientHeight }));
    expect(end, String(size.width)).toBeGreaterThan(height);
    // Not before one height of the column has gone by, and the cards do not move when it comes.
    await todo.evaluate((e, top) => e.scrollTo({ top, behavior: "instant" }), height - 1);
    await expect(button).toBeHidden();
    expect(await shown()).toBe(0);
    const seen: { x: number; y: number }[] = [];
    for (const y of steps(height + 1, end, 11)) {
      const where = `${size.width}x${size.height} at ${y}`;
      await todo.evaluate((e, top) => e.scrollTo({ top, behavior: "instant" }), y);
      await expect(button, where).toBeVisible();
      await expect(button, where).toBeInViewport({ ratio: 1 });
      await expect.poll(shown, { message: where }).toBe(1);
      expect(await under(button), where).toEqual([]);
      expect(await onTop(button), where).toBe(true);
      // The column itself stayed as high as it was.
      expect(await todo.evaluate((e) => e.clientHeight), where).toBe(height);
      const { x, y: top } = await box(button);
      seen.push({ x, y: top });
    }
    expect(new Set(seen.map((at) => `${at.x} ${at.y}`)).size, String(size.width)).toBe(1);
    // The page itself has not moved and shows no button of its own.
    expect(await scrolled(page)).toBe(0);
    await expect(page.getByRole("button", { name: "Back to top", exact: true })).toBeHidden();
    await button.click();
    await expect.poll(() => todo.evaluate((e) => e.scrollTop)).toBe(0);
    await expect(todo).toBeFocused();
    await expect(button).toBeHidden();
    // Only a column longer than twice its height has such a line.
    const lines = await page.locator(".column").evaluateAll((all) =>
      all.map((column) => {
        const body = column.querySelector(".column-body");
        const line = column.querySelector<HTMLElement>(".column-top");
        return [line !== null && !line.hidden, (body?.scrollHeight ?? 0) > 2 * ((body?.clientHeight ?? 0) + (line?.offsetHeight ?? 0))];
      }),
    );
    for (const [has, long] of lines) expect(has, String(size.width)).toBe(long);
    expect(lines.filter(([has]) => !has).length, String(size.width)).toBeGreaterThan(0);
  }

  // Under an open ticket's panel where that covers the column, not over it.
  await fillColumn(request, "done");
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto("/board?product=PDF&ticket=PDF-4");
  const panel = page.getByRole("complementary");
  await expect(panel).toBeVisible();
  for (const [name, covered] of [
    ["To do", false],
    ["Done", true],
  ] as const) {
    const column = page.getByRole("region", { name: new RegExp(`^${name} \\d+$`) });
    await expect(column.locator(".ticket-card").nth(43)).toBeAttached();
    await column.evaluate((e) => e.scrollTo({ top: e.scrollHeight, behavior: "instant" }));
    const own = page.getByRole("button", { name: `Back to top of ${name}` });
    await expect(own).toBeVisible();
    const at = await box(own);
    const over = await box(panel);
    expect(at.x + at.width > over.x, name).toBe(covered);
    expect(await onTop(own), name).toBe(!covered);
  }
});

test("On a phone every long page has the way back to the top on the way down.", async ({ page, request }) => {
  await fill(request);
  for (let n = 1; n <= 30; n++) await request.post("/api/v1/tickets/PDF-8/comments", { data: { body: `Comment number ${n}` } });
  await page.setViewportSize({ width: 390, height: 600 });
  const button = page.getByRole("button", { name: "Back to top", exact: true });
  for (const address of ["/", "/plan/2", "/list", "/timeline", "/ticket/PDF-8", "/reports?product=PDF", "/products/PDF/how-it-runs", "/settings/look"]) {
    await page.goto(address);
    await expect(page.locator("main")).toBeVisible();
    await expect(page.locator(".skeleton")).toHaveCount(0);
    await expect(button, address).toBeHidden();
    await expect.poll(() => rest(page), { message: address }).toBeGreaterThan(600);
    const end = await rest(page);
    // Over nothing that can be pressed at any of them, nor over the status line at the end.
    for (const y of steps(601, end, 5)) await there(page, button, y, `${address} at ${y}`);
    const status = await box(page.locator(".status-line"));
    expect((await box(button)).y + (await box(button)).height, address).toBeLessThanOrEqual(status.y + 1);
    await button.click();
    await expect.poll(() => scrolled(page), { message: address }).toBe(0);
    await expect(button, address).toBeHidden();
  }
});
