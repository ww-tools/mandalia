import { expect, type Page, test } from "@playwright/test";

const MADE = ["PDF Binder", "Book Club Votes", "Keep track of my plants"];

// Tall enough for every row to be in sight: a mouse cannot press what is not.
test.use({ viewport: { width: 1280, height: 1700 } });
const names = (page: Page) => page.locator(".product h3 a");
const handle = (page: Page, name: string) => page.getByRole("button", { name: `Move ${name}`, exact: true });
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });

async function choices(page: Page): Promise<string[]> {
  await page.goto("/board");
  await expect(page.getByRole("combobox", { name: "Product" })).toBeVisible();
  return (await page.getByRole("combobox", { name: "Product" }).locator("option").allTextContents()).map((words) => words.trim());
}

/** Takes a row by its handle and lets go over the handle of another. */
async function drag(page: Page, from: string, to: string): Promise<void> {
  const a = await handle(page, from).boundingBox();
  const b = await handle(page, to).boundingBox();
  if (!a || !b) throw new Error("no handle");
  await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2, b.y, { steps: 10 });
  await page.mouse.up();
}

test.beforeEach(async ({ page, request }) => {
  await request.post("/test/reset", { data: {} });
  await page.goto("/");
  await expect(names(page)).toHaveText(MADE);
});

test("A browser test drags the last product to the top, loads the page again, and finds the new order on Home and in the choice of product on the board. The same with the keyboard only.", async ({
  page,
  request,
}) => {
  const [pdf, book, plants] = MADE as [string, string, string];
  await drag(page, plants, pdf);
  await expect(names(page)).toHaveText([plants, pdf, book]);
  // The click that ends a drag opens nothing.
  await expect(page.getByRole("menu")).toHaveCount(0);
  await page.reload();
  await expect(names(page)).toHaveText([plants, pdf, book]);
  expect(await choices(page)).toEqual(["All products", plants, pdf, book]);

  await request.post("/test/reset", { data: {} });
  await page.goto("/");
  await expect(names(page)).toHaveText(MADE);
  await handle(page, plants).focus();
  await page.keyboard.press("Enter");
  await expect(item(page, "Move up")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  // "Move down" is passed over: the last one cannot go further.
  await expect(item(page, "Move to the top")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(names(page)).toHaveText([plants, pdf, book]);
  await expect(handle(page, plants)).toBeFocused();
  await expect(page.getByText(`${plants} moved to place 1 of 3.`)).toBeAttached();
  await page.reload();
  await expect(names(page)).toHaveText([plants, pdf, book]);
  expect(await choices(page)).toEqual(["All products", plants, pdf, book]);
});

test("the menu of a handle moves a product one place, and the focus stays with it", async ({ page }) => {
  const [pdf, book, plants] = MADE as [string, string, string];
  await handle(page, pdf).click();
  await expect(item(page, "Move up")).toBeDisabled();
  await item(page, "Move down").click();
  await expect(names(page)).toHaveText([book, pdf, plants]);
  await expect(handle(page, pdf)).toBeFocused();
  await handle(page, pdf).press("Enter");
  await item(page, "Move up").press("Enter");
  await expect(names(page)).toHaveText(MADE);
  await expect(handle(page, pdf)).toBeFocused();
});

test("only the handle drags a row: marking text does not, and what is in the row goes on working", async ({ page, request }) => {
  const words = await page.getByText("9 tickets open, 6 finished").boundingBox();
  if (!words) throw new Error("no words");
  await page.mouse.move(words.x + 2, words.y + words.height / 2);
  await page.mouse.down();
  await page.mouse.move(words.x + words.width - 2, words.y + 300, { steps: 10 });
  await page.mouse.up();
  await expect(names(page)).toHaveText(MADE);
  expect(await (await request.get("/test/seen")).json()).toEqual([]);
  await page.getByRole("link", { name: "PDF Binder", exact: true }).click();
  await expect(page).toHaveURL(/\/products\/PDF$/);
});

for (const [how, fail, why] of [
  [
    "refused",
    (page: Page) => page.route("**/products/order", (route) => route.fulfill({ status: 500, json: { code: "x", message: "The disk is full.", fix: "" } })),
    "The disk is full.",
  ],
  ["not answering", async (page: Page) => void (await page.request.post("/test/mode", { data: { mode: "down" } })), "That was not saved"],
] as const) {
  test(`a row goes back and says why when mandalia is ${how}`, async ({ page }) => {
    await fail(page);
    await handle(page, "Keep track of my plants").click();
    await item(page, "Move to the top").click();
    await expect(page.getByText(why).first()).toBeVisible();
    await expect(names(page)).toHaveText(MADE);
  });
}

test("two windows show the same order, and the last change wins", async ({ page, context }) => {
  const [pdf, book, plants] = MADE as [string, string, string];
  const other = await context.newPage();
  await other.goto("/");
  await handle(page, plants).click();
  await item(page, "Move to the top").click();
  await expect(names(other)).toHaveText([plants, pdf, book]);
  await handle(other, book).click();
  await item(other, "Move to the top").click();
  await expect(names(page)).toHaveText([book, plants, pdf]);
});

test("one product has no handle", async ({ page, request }) => {
  const { products } = (await (await request.get("/api/v1/state")).json()) as { products: unknown[] };
  await request.post("/test/state", { data: { products: products.slice(0, 1) } });
  await expect(names(page)).toHaveText(["PDF Binder"]);
  await expect(page.getByRole("button", { name: /^Move / })).toHaveCount(0);
});

test.describe("by touch", () => {
  test.use({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });

  /** One finger from the handle of a product upwards, after resting on it for so long. */
  async function swipe(page: Page, name: string, rest: number, by: number): Promise<void> {
    await handle(page, name).evaluate((grip) => grip.scrollIntoView({ block: "center" }));
    const box = await handle(page, name).boundingBox();
    if (!box) throw new Error("no handle");
    const finger = await page.context().newCDPSession(page);
    const at = (y: number) => [{ x: box.x + box.width / 2, y }];
    const start = box.y + box.height / 2;
    await finger.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: at(start) });
    await page.waitForTimeout(rest);
    for (let i = 1; i <= 20; i++) {
      await finger.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: at(start + (by * i) / 20) });
      await page.waitForTimeout(16);
    }
    await finger.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  }

  test("a held handle takes its row along", async ({ page }) => {
    const [pdf, book, plants] = MADE as [string, string, string];
    await swipe(page, book, 600, -330);
    await expect(names(page)).toHaveText([book, pdf, plants]);
  });

  test("a finger that does not rest scrolls the page", async ({ page }) => {
    const before = await handle(page, "Book Club Votes").evaluate((grip) => {
      grip.scrollIntoView({ block: "center" });
      return scrollY;
    });
    await swipe(page, "Book Club Votes", 0, 200);
    await expect.poll(() => page.evaluate(() => scrollY)).toBeLessThan(before);
    await expect(names(page)).toHaveText(MADE);
    await expect(page.getByRole("menu")).toHaveCount(0);
  });

  test("a tap opens the menu", async ({ page }) => {
    await handle(page, "Book Club Votes").tap();
    await expect(item(page, "Move to the top")).toBeVisible();
  });
});
