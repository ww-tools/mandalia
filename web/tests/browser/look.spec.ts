import { expect, test } from "@playwright/test";

/** As this browser remembers it from before mandalia used the shared library. */
const BEFORE = { colors: "plum", light: "lamplight", typefaces: "clear", text_size: "large", still: true };
const DRESSED = { "data-colors": "plum", "data-light": "lamplight", "data-type": "clear", "data-size": "large", "data-still": "true" };

test("the look chosen before is kept", async ({ page }) => {
  await page.request.post("/test/reset", { data: {} });
  await page.request.post("/test/state", { data: { settings: BEFORE } });
  await page.addInitScript((look) => localStorage.setItem("look", look), JSON.stringify(BEFORE));
  // Before mandalia has answered, the page already wears what was remembered, now in the library's words.
  await page.route("**/api/v1/state", () => {});
  await page.goto("/settings/look");
  const html = page.locator("html");
  for (const [name, value] of Object.entries(DRESSED)) await expect(html).toHaveAttribute(name, value);
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem("look") ?? "null"))).toEqual({
    colors: "plum",
    type: "clear",
    size: "large",
    still: true,
  });

  await page.unroute("**/api/v1/state");
  await page.reload();
  for (const name of ["Plum and blush", "By lamplight", "Large", "Clearest to read", "Always still"])
    await expect(page.getByRole("radio", { name, exact: true })).toBeChecked();
  for (const [name, value] of Object.entries(DRESSED)) await expect(html).toHaveAttribute(name, value);
});
