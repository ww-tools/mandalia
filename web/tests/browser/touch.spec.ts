import { expect, type Locator, test } from "@playwright/test";

/* The design tests look with a mouse, so what only a finger's screen does to a page is held here. */
test.use({ viewport: { width: 360, height: 800 }, hasTouch: true, isMobile: true });

/** Each button's room left and right of its words. */
const rooms = (buttons: Locator) =>
  buttons.evaluateAll((all) =>
    all.map((button) => {
      const words = document.createRange();
      words.selectNodeContents(button);
      const [outer, inner] = [button.getBoundingClientRect(), words.getBoundingClientRect()];
      const { paddingLeft, paddingRight } = getComputedStyle(button);
      return Math.round(Math.min(inner.left - outer.left - parseFloat(paddingLeft), outer.right - inner.right - parseFloat(paddingRight)));
    }),
  );

test("a button beside words keeps its room under a finger", async ({ page, request }) => {
  await request.post("/test/reset", { data: {} });
  await request.post("/test/state", { data: { settings: { text_size: "largest" } } });
  for (const [path, count] of [
    ["/products/BOOK/how-it-runs", 3],
    ["/ticket/PDF-8", 2],
  ] as const) {
    await page.goto(path);
    const buttons = page.getByRole("button", { name: /^Remove (openlibrary\.org|hardcover\.app|isbndb\.com|the link to )/ });
    await expect(buttons).toHaveCount(count);
    for (const room of await rooms(buttons)) expect(room, path).toBeGreaterThanOrEqual(0);
  }
});

/* The measures are those from before Petal was a package. A tablet has the wide page and a finger's rules at once. */
for (const width of [768, 1024, 1280])
  test.describe(`on a tablet ${width} px wide`, () => {
    test.use({ viewport: { width, height: 900 } });

    test("the top bar's links keep their distance", async ({ page, request }) => {
      await request.post("/test/reset", { data: {} });
      await page.goto("/timeline?product=PDF");
      const links = page.locator(".top-pages a");
      await expect(links.first()).toBeVisible();
      const gaps = await links.evaluateAll((all) =>
        all.slice(1).map((link, i) => Math.round(link.getBoundingClientRect().left - (all[i]?.getBoundingClientRect().right ?? 0))),
      );
      expect(gaps.length).toBeGreaterThan(3);
      for (const gap of gaps) expect(gap).toBe(4);
    });

    test("a ticket's name is level with its bar on the timeline", async ({ page, request }) => {
      await request.post("/test/reset", { data: {} });
      await page.goto("/timeline?product=PDF");
      const names = page.locator(".tl-row.one .time-name");
      await expect(names.first()).toBeVisible();
      const off = await names.evaluateAll((all) =>
        all.map((name) => {
          const words = document.createRange();
          words.selectNodeContents(name);
          const [row, text] = [name.closest(".tl-row")?.getBoundingClientRect(), words.getBoundingClientRect()];
          return Math.abs((row?.top ?? 0) + (row?.height ?? 0) / 2 - text.top - text.height / 2);
        }),
      );
      for (const far of off) expect(far).toBeLessThanOrEqual(2);
    });

    test("a table's rows do not grow under a finger", async ({ page, request }) => {
      await request.post("/test/reset", { data: {} });
      // Below 1024 px the list is no table of single lines.
      await page.goto(width < 1024 ? "/reports" : "/list");
      if (width < 1024) await page.getByText("Show as a table").first().click();
      const rows = page.locator(width < 1024 ? ".figures-table tbody tr" : ".tickets tbody tr");
      await expect(rows.first()).toBeVisible();
      const heights = await rows.evaluateAll((all) => all.map((row) => row.getBoundingClientRect().height));
      // A row of the list holds a control of 44 px and its line.
      expect(Math.min(...heights)).toBeLessThan(width < 1024 ? 42 : 46);
    });
  });
