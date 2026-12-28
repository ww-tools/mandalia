import { expect, test } from "@playwright/test";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

test("An address with a key from before opens the same ticket and product, and shows the new key.", async ({ page }) => {
  for (const [old, now] of [
    ["/ticket/PDFB-4", "/ticket/PDF-4"],
    ["/?ticket=pdfb-4", "/?ticket=PDF-4"],
    ["/board?product=PDFB&ticket=PDFB-4", "/board?product=PDF&ticket=PDF-4"],
    ["/list?product=PDFB", "/list?product=PDF"],
    ["/reports?product=PDFB", "/reports?product=PDF"],
    ["/products/PDFB/releases", "/products/PDF/releases"],
  ] as const) {
    await page.goto(old);
    await expect(page).toHaveURL(now);
  }
  await page.goto("/ticket/PDFB-4");
  await expect(page.getByRole("textbox", { name: "Title" })).toHaveValue("Put the files together into one");
});

test("The letters on a product's tickets are changed on its page, and the old ones go on working.", async ({ page }) => {
  await page.goto("/products/BOOK/how-it-runs");
  await expect(page.getByText("Tickets are numbered BOOK-1")).toBeVisible();
  await page.getByRole("button", { name: "Change letters" }).click();
  const field = page.getByRole("textbox", { name: "Letters before ticket numbers" });
  await field.fill("pdf");
  await page.getByRole("button", { name: "Save letters" }).click();
  await expect(page.getByText("PDF is or was another product's.")).toBeVisible();
  await expect(field).toHaveValue("pdf");
  await field.fill("bcv");
  await page.getByRole("button", { name: "Save letters" }).click();
  await expect(page).toHaveURL("/products/BCV/how-it-runs");
  await expect(page.getByText("Tickets are numbered BCV-1")).toBeVisible();
  await page.goto("/ticket/BOOK-4");
  await expect(page).toHaveURL("/ticket/BCV-4");
});
