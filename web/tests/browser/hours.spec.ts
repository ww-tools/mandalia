import { expect, type Page, test } from "@playwright/test";

test.use({ timezoneId: "Europe/Berlin", locale: "en-US" });
test.beforeEach(async ({ page }) => {
  await page.request.post("/test/reset", { data: {} });
});

const hours = async (page: Page) => (await (await page.request.get("/api/v1/state")).json()).settings.hours;

test("work hours are chosen by the keyboard or a quick choice, said in words and kept", async ({ page }) => {
  await page.goto("/settings/hours");
  await expect(page.getByText("Tickets: at any time.")).toBeVisible();
  await expect(page.getByText("Performance hunts: never.")).toBeVisible();
  const tickets = page.getByRole("group", { name: "When mandalia works on tickets" });
  await tickets.getByText("Chosen hours").click();
  await expect(page.getByText("Tickets: no hour is chosen yet, so never.")).toBeVisible();
  await page.getByRole("button", { name: "Nights" }).click();
  await expect(page.getByText(/Tickets: every day from 10\s+PM to 8\s+AM\./)).toBeVisible();
  // Days down, hours across: one stop for Tab, and the arrows move from there.
  await page.getByRole("checkbox", { name: /^Tickets, Monday 12\s+AM$/ }).focus();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("checkbox", { name: /^Tickets, Tuesday 1\s+AM$/ })).toBeFocused();
  await page.keyboard.press("Space");
  await expect.poll(async () => (await hours(page)).tickets.days[1]).toEqual([0, 2, 3, 4, 5, 6, 7, 22, 23]);
  await page.reload();
  await expect(page.getByRole("checkbox", { name: /^Tickets, Tuesday 1\s+AM$/ })).not.toBeChecked();
});

test("on a phone the grid stands on its side", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/settings/hours");
  await page.getByRole("group", { name: "When mandalia works on tickets" }).getByText("Chosen hours").click();
  await page.getByRole("checkbox", { name: /^Tickets, Monday 12\s+AM$/ }).focus();
  await page.keyboard.press("ArrowRight");
  await expect(page.getByRole("checkbox", { name: /^Tickets, Tuesday 12\s+AM$/ })).toBeFocused();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test("Home says when tickets go on, works now and takes that back", async ({ page }) => {
  const next = new Date(Date.now() + 3 * 3600_000).toISOString();
  const line = { open: false, next, waiting: 2, lifted_until: null };
  await page.request.post("/test/state", { data: { hours: { tickets: line, hunts: { ...line, waiting: 0 } } } });
  await page.goto("/");
  const home = page.getByRole("main");
  await expect(home.getByText(/^Tickets go on at /)).toBeVisible();
  await expect(home.getByText(/Performance hunts/)).toBeHidden();
  await home.getByRole("button", { name: "Work now" }).click();
  await expect(home.getByText(/^Tickets work now, outside their hours, until /)).toBeVisible();
  await home.getByRole("button", { name: "Keep to the hours" }).click();
  await expect(home.getByText(/^Tickets go on at /)).toBeVisible();
  await expect(page.getByRole("contentinfo").getByText(/^Tickets go on at /)).toBeVisible();
  await page.goto("/board");
  await expect(page.getByRole("main").getByText(/^Tickets go on at /)).toBeVisible();
});

test("Work hours lists the products with a switch for performance hunts and the day of the last one", async ({ page }) => {
  const { products } = await (await page.request.get("/api/v1/state")).json();
  const [first, second] = products;
  const hunted = [{ ...first, hunted_at: new Date().toISOString() }, { ...second, hunting: true }, ...products.slice(2)];
  await page.request.post("/test/state", { data: { products: hunted } });
  await page.goto("/settings/hours");
  const rows = page.getByRole("main").getByRole("listitem");
  await expect(rows.filter({ hasText: first.name })).toContainText(/Last hunt \w+/);
  await expect(rows.filter({ hasText: second.name })).toContainText("Being hunted now");
  await expect(rows.nth(2)).toContainText("Never hunted");
  await expect(page.getByRole("contentinfo")).toContainText(`Looking for speed-ups in ${second.name}.`);
  const one = page.getByRole("switch", { name: `Performance hunts of ${first.name}` });
  await expect(one).toBeChecked();
  await one.click();
  await expect(one).not.toBeChecked();
  await page.reload();
  await expect(one).not.toBeChecked();
});

test("the switch of a product moves at once, and goes back with a message if it cannot be saved", async ({ page }) => {
  const { products } = await (await page.request.get("/api/v1/state")).json();
  let answer = () => {};
  const asked = new Promise<void>((done) => {
    answer = done;
  });
  await page.route("**/api/v1/products/*", async (route) => {
    await asked;
    await route.abort();
  });
  await page.goto("/settings/hours");
  const one = page.getByRole("switch", { name: `Performance hunts of ${products[0].name}` });
  await one.click();
  await expect(one).not.toBeChecked();
  answer();
  await expect(page.getByText("That was not saved, because mandalia is not answering.")).toBeVisible();
  await expect(one).toBeChecked();
});
