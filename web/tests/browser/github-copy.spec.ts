import { type APIRequestContext, expect, type Page, test } from "@playwright/test";

const changes = async (request: APIRequestContext): Promise<unknown> => (await request.get("/test/seen")).json();
const section = (page: Page) => page.locator(".setting", { has: page.getByRole("heading", { name: "On GitHub" }) });

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

test("a product's settings show its link on GitHub and when it was last updated", async ({ page }) => {
  await page.goto("/settings/products?product=PDF");
  const on = section(page);
  await expect(on.getByRole("link", { name: "github.com/wren/pdf-binder" })).toHaveAttribute("href", "https://github.com/wren/pdf-binder");
  await expect(on.getByText("Last updated 38 min ago.")).toBeVisible();
  await expect(on.getByText("A repository is a place on GitHub")).toBeVisible();
  await expect(on.getByRole("radio", { name: "Keep a private copy on GitHub" })).toBeChecked();
  await expect(on.getByRole("link", { name: "Connect GitHub" })).toHaveCount(0);
});

test("what stopped it is said, and the switch keeps it only on this computer", async ({ page, request }) => {
  await page.goto("/settings/products?product=BOOK");
  const on = section(page);
  const note = on.getByText("Something was changed on GitHub, so mandalia stopped updating it there.");
  await expect(note).toBeVisible();
  await on.getByText("Only on this computer", { exact: true }).click();
  await expect(on.getByRole("radio", { name: "Only on this computer" })).toBeChecked();
  await expect(note).toHaveCount(0);
  await expect(on.getByText("nothing was deleted")).toBeVisible();
  await expect(on.getByRole("link", { name: "github.com/wren/book-club-votes" })).toBeVisible();
  expect(await changes(request)).toEqual([{ method: "PATCH", path: "/products/BOOK", body: { github: false } }]);
});

test("a product that was never sent says nothing of a date while it is off", async ({ page, request }) => {
  await page.goto("/settings/products?product=NEW3");
  const on = section(page);
  await expect(on.getByRole("radio", { name: "Only on this computer" })).toBeChecked();
  await expect(on.getByText("updated on GitHub yet")).toHaveCount(0);
  await on.getByText("Keep a private copy on GitHub").click();
  await expect(on.getByText("It has not been updated on GitHub yet.")).toBeVisible();
  expect(await changes(request)).toEqual([{ method: "PATCH", path: "/products/NEW3", body: { github: true } }]);
});

test("without a connection the settings say so and lead to it", async ({ page, request }) => {
  await request.post("/test/github", { data: { state: "idle" } });
  await page.goto("/settings/products?product=PDF");
  await expect(section(page).getByText("GitHub is not connected, so nothing is sent there.")).toBeVisible();
  await section(page).getByRole("link", { name: "Connect GitHub" }).click();
  await expect(page).toHaveURL(/\/settings\/github$/);
  await expect(page.getByText("A repository is a place on GitHub")).toHaveCount(1);
});

test("the question about a key is answered where the product's copy is shown", async ({ page, request }) => {
  await request.post("/test/github-question", { data: { key: "PDF" } });
  await page.goto("/settings/products?product=PDF");
  const on = section(page);
  await expect(on.getByText("there is a private key in src/config.js")).toBeVisible();
  await on.getByRole("button", { name: "Keep it on this computer" }).click();
  await expect(on.getByText("there is a private key")).toHaveCount(0);
  expect(await changes(request)).toEqual([{ method: "POST", path: "/questions/951/answer", body: { option: 0 } }]);
});

test("removing a product says that its copy on GitHub stays", async ({ page }) => {
  await page.goto("/settings/products?product=PDF");
  await expect(page.getByText("Its copy on GitHub stays too.")).toBeVisible();
  await page.goto("/settings/products?product=NEW3");
  await expect(page.getByText("Its folder stays on this computer.")).toBeVisible();
  await expect(page.getByText("Its copy on GitHub stays too.")).toHaveCount(0);
});

test("a product's row at home leads to GitHub without opening the product", async ({ page, context }) => {
  await context.route("https://github.com/**", (route) => route.fulfill({ body: "GitHub" }));
  await page.goto("/");
  await expect(page.getByRole("link", { name: "Keep track of my plants on GitHub" })).toHaveCount(0);
  const link = page.getByRole("link", { name: "PDF Binder on GitHub" });
  await expect(link).toHaveAttribute("href", "https://github.com/wren/pdf-binder");
  const opened = context.waitForEvent("page");
  await link.click();
  await expect(await opened).toHaveURL("https://github.com/wren/pdf-binder");
  expect(new URL(page.url()).pathname).toBe("/");
});
