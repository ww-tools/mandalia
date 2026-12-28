import { expect, type Page, test } from "@playwright/test";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

const tab = (page: Page, name: string) => page.getByRole("navigation", { name: /^Parts of/ }).getByRole("link", { name, exact: true });
const top = (page: Page, name: string) => page.getByRole("navigation", { name: "Pages" }).getByRole("link", { name, exact: true });

test("A browser test goes from Home to a product, through each part, and back with the browser's own button, and finds every setting of today there.", async ({
  page,
}) => {
  await page.goto("/");
  await page.getByRole("link", { name: "PDF Binder", exact: true }).click();
  await expect(page).toHaveURL("/products/PDF");
  await expect(page.getByRole("combobox", { name: "Product" })).toHaveValue("PDF");
  await expect(page.getByText("Put several PDF files together into one")).toBeVisible();
  await expect(page.getByRole("link", { name: "Open", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
  await expect(page.getByRole("list", { name: "Finished last" }).getByRole("listitem")).toHaveCount(3);

  await tab(page, "Milestones").click();
  await expect(page).toHaveURL("/products/PDF/milestones");
  await expect(page.getByRole("textbox", { name: "Name of a new milestone" })).toBeVisible();
  await tab(page, "Areas").click();
  await expect(page).toHaveURL("/products/PDF/areas");
  await expect(page.getByRole("textbox", { name: "Name of a new area" })).toBeVisible();
  await tab(page, "Releases").click();
  await expect(page).toHaveURL("/products/PDF/releases");
  await expect(page.getByRole("list", { name: "Versions" })).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Number of a new version" })).toBeVisible();

  await tab(page, "How it runs").click();
  await expect(page).toHaveURL("/products/PDF/how-it-runs");
  for (const name of ["Name", "Internet", "When a change is finished", "On GitHub", "Libraries", "Things it does by the clock", "Remove it"])
    await expect(page.getByRole("heading", { name, exact: true })).toBeVisible();
  await expect(page.getByRole("heading", { level: 2 }).last()).toHaveText("Remove it");
  for (const name of ["Rename", "Add site", "Remove this product"]) await expect(page.getByRole("button", { name, exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: /^Publish it/ }).first()).toBeVisible();
  await expect(page.getByRole("radio", { name: "It may use the internet" })).toBeVisible();
  await expect(page.getByRole("radio", { name: "Publish it by itself" })).toBeVisible();
  await expect(page.getByRole("radio", { name: "Keep a private copy on GitHub" })).toBeVisible();
  await expect(page.getByLabel("Name of the site")).toBeVisible();
  await expect(page.getByRole("list", { name: "It uses" })).toBeVisible();

  for (const part of ["releases", "areas", "milestones", ""]) {
    await page.goBack();
    await expect(page).toHaveURL(part === "" ? "/products/PDF" : `/products/PDF/${part}`);
  }
  await page.goBack();
  await expect(page).toHaveURL("/");
  await expect(page.getByRole("heading", { name: "Your products" })).toBeVisible();
});

test("The old address of a product's settings leads to its new page.", async ({ page }) => {
  await page.goto("/");
  await page.goto("/settings/products?product=BOOK");
  await expect(page).toHaveURL("/products/BOOK/how-it-runs");
  await expect(page.getByRole("combobox", { name: "Product" })).toHaveValue("BOOK");
  await expect(page.getByRole("heading", { name: "Remove it" })).toBeVisible();
  // The old address is not kept behind, or Back would come straight here again.
  await page.goBack();
  await expect(page).toHaveURL("/");

  await page.goto("/settings/products");
  await expect(page).toHaveURL("/products/BOOK/how-it-runs");
  await page.goto("/settings/look");
  await expect(page.getByRole("navigation", { name: "Settings" }).getByRole("link", { name: "Products" })).toHaveCount(0);
});

test("the Products tab opens the product last looked at, and the other tabs keep it", async ({ page }) => {
  await page.goto("/");
  await top(page, "Products").click();
  await expect(page).toHaveURL("/products/PDF");
  await page.getByRole("combobox", { name: "Product" }).selectOption("BOOK");
  await expect(page).toHaveURL("/products/BOOK");
  await top(page, "Board").click();
  await expect(page).toHaveURL("/board?product=BOOK");
  await top(page, "Home").click();
  await top(page, "Products").click();
  await expect(page).toHaveURL("/products/BOOK");
});

test("a product's name on Board, List, Timeline, Reports and a ticket leads to its page", async ({ page }) => {
  for (const from of ["/board?product=PDF", "/list?product=PDF", "/reports?product=PDF"]) {
    await page.goto(from);
    await page.getByRole("link", { name: "About PDF Binder" }).click();
    await expect(page).toHaveURL("/products/PDF");
  }
  for (const from of ["/timeline", "/ticket/PDF-8", "/board?ticket=PDF-8"]) {
    await page.goto(from);
    await page.getByRole("link", { name: "PDF Binder", exact: true }).first().click();
    await expect(page).toHaveURL("/products/PDF");
  }
});

test("with no products the tab says so and leads to Home, and an unknown product is said too", async ({ page, request }) => {
  await page.goto("/products/GONE");
  await expect(page.getByRole("heading", { name: "There is no such product." })).toBeVisible();
  await request.post("/test/state", { data: { products: [], questions: [] } });
  await top(page, "Products").click();
  await expect(page.getByRole("heading", { name: "There are no products yet." })).toBeVisible();
  await page.getByRole("link", { name: "Go to Home" }).click();
  await expect(page).toHaveURL("/");
});

test("removing a product goes on to one that is left, and to the plain tab after the last", async ({ page, request }) => {
  const remove = async (name: string): Promise<void> => {
    await expect(page.getByRole("combobox", { name: "Product" }).locator("option:checked")).toHaveText(name);
    // Removing cannot be undone, so the button has to be held.
    await page.getByRole("button", { name: "Remove this product" }).click({ delay: 1300 });
  };
  await page.goto("/products/BOOK/how-it-runs");
  await remove("Book Club Votes");
  await expect(page).toHaveURL("/products/PDF");
  await expect(page.getByRole("combobox", { name: "Product" })).toHaveValue("PDF");
  await expect(page.getByRole("combobox", { name: "Product" }).getByRole("option", { name: "Book Club Votes" })).toHaveCount(0);

  const state = await (await request.get("/api/v1/state")).json();
  await request.post("/test/state", { data: { products: state.products.filter((p: { key: string }) => p.key === "PDF"), questions: [] } });
  await page.goto("/products/PDF/how-it-runs");
  await remove("PDF Binder");
  await expect(page).toHaveURL("/products");
  await expect(page.getByRole("heading", { name: "There are no products yet." })).toBeVisible();
});
