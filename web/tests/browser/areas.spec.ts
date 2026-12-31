import { expect, type Page, test } from "@playwright/test";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

const areas = (page: Page) => page.getByRole("list", { name: "Areas" }).getByRole("listitem").and(page.locator(".area"));

const areasOf = async (page: Page, query: string): Promise<(number | null)[]> =>
  ((await (await page.request.get(`/api/v1/tickets?product=PDF${query}`)).json()) as { component_id: number | null }[]).map((t) => t.component_id);

async function more(page: Page, area: string, item: string): Promise<void> {
  await page.getByRole("button", { name: `More for ${area}` }).click();
  await page.getByRole("menuitem", { name: item }).click();
}

test("A browser test filters the board by an area, and opens an area from a ticket.", async ({ page }) => {
  await page.goto("/board?product=PDF");
  const card = (key: string) => page.locator(`[data-key="${key}"]`);
  await expect(card("PDF-4")).toBeVisible();
  await page.getByRole("combobox", { name: "Area" }).selectOption({ label: "Pages" });
  await expect(page).toHaveURL("/board?product=PDF&area=6");
  await expect(card("PDF-3")).toBeVisible();
  await expect(card("PDF-4")).toHaveCount(0);

  await page.goto("/ticket/PDF-4");
  await page.getByRole("link", { name: "About Saving" }).click();
  await expect(page).toHaveURL("/products/PDF/areas?open=2");
  const saving = page.getByRole("listitem", { name: "Saving", exact: true });
  await expect(saving.getByRole("link", { name: "Saving", exact: true })).toHaveAttribute("aria-expanded", "true");
  await expect(saving.getByRole("textbox", { name: "What belongs to Saving" })).toHaveValue("Writing the finished file and where it goes.");
  await expect(saving.getByRole("list").first().getByRole("listitem").first()).toBeVisible();
});

test("The areas say what each is for and where most open work is, open ones first.", async ({ page }) => {
  await page.goto("/products/PDF/areas");
  await expect(areas(page).first()).toBeVisible();
  const open = await Promise.all((await areas(page).all()).map(async (a) => Number(/(\d+) open,/.exec((await a.textContent()) ?? "")?.[1])));
  expect(open).toEqual([...open].sort((a, b) => b - a));
  const first = (await areas(page).first().getAttribute("aria-label")) ?? "";
  await expect(page.getByText(`Most open work is in ${first}: ${open[0]} of `)).toBeVisible();
  await expect(page.getByText("Taking in PDF files and showing what is in them.")).toBeVisible();

  await page.getByRole("link", { name: "Reading files", exact: true }).click();
  const states = await page.getByRole("listitem", { name: "Reading files" }).locator("h4").allTextContents();
  expect(states.at(-1)).toContain("Done");
});

test("An area is renamed, joined into another and removed, and its tickets always have one.", async ({ page }) => {
  await page.goto("/products/PDF/areas?open=2");
  const name = page.getByRole("textbox", { name: "Name of area Saving" });
  await name.fill("Pages");
  await name.press("Enter");
  await expect(page.getByText("Another area has this name.", { exact: false })).toBeVisible();
  await name.fill("The finished file");
  await name.press("Enter");
  await expect(page.getByRole("link", { name: "The finished file", exact: true })).toBeVisible();

  const before = await areasOf(page, "");
  await more(page, "The finished file", "Join into…");
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("button", { name: "Join them" })).toHaveCount(0);
  await dialog.getByRole("combobox", { name: "Join into" }).selectOption({ label: "Pages" });
  await dialog.getByRole("button", { name: "Join them" }).click();
  await expect(page.getByRole("link", { name: "The finished file", exact: true })).toHaveCount(0);
  await expect(page).toHaveURL("/products/PDF/areas?open=6");
  expect(await areasOf(page, "")).toEqual(before.map((a) => (a === 2 ? 6 : a)));

  await more(page, "Pages", "Remove…");
  await dialog.getByRole("combobox").selectOption({ label: "Reading files" });
  await dialog.getByRole("button", { name: "Remove area" }).focus();
  await page.keyboard.down("Enter");
  await expect(page.getByRole("link", { name: "Pages", exact: true }).and(page.locator(".area a"))).toHaveCount(0);
  await page.keyboard.up("Enter");
  expect(await areasOf(page, "")).toEqual(before.map((a) => (a === 2 || a === 6 ? 1 : a)));
  // The only one left can be neither joined nor removed without another to go to.
  await page.getByRole("button", { name: "More for Reading files" }).click();
  await expect(page.getByRole("menuitem", { name: "Join into…" })).toHaveCount(0);
  await page.getByRole("menuitem", { name: "Remove…" }).click();
  await expect(dialog.getByText("need another area to go to", { exact: false })).toBeVisible();
  await dialog.getByRole("button", { name: "Cancel" }).click();

  // One without tickets is simply removed.
  await page.getByRole("textbox", { name: "Name of a new area" }).fill("Printing");
  await page.getByRole("button", { name: "Add area" }).click();
  await expect(page.getByRole("textbox", { name: "Name of area Printing" })).toBeVisible();
  await page.getByRole("button", { name: "More for Printing" }).click();
  // The menu takes the focus to its first item a moment after it opens.
  await expect(page.getByRole("menuitem", { name: "Join into…" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(page.getByRole("menuitem", { name: "Remove", exact: true })).toBeFocused();
  await page.keyboard.down("Enter");
  await expect(page.getByRole("link", { name: "Printing", exact: true })).toHaveCount(0);
  await page.keyboard.up("Enter");
});
