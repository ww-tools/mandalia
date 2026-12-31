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
