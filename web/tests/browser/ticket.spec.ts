import { expect, type Locator, type Page, test } from "@playwright/test";

const LONG = Array.from({ length: 40 }, (_, n) => `Paragraph ${n + 1} says more about what the finished file should look like.`).join("\n\n");
/** The control of each detail that can be changed, by its name, in the order they stand. */
const CONTROLS = [
  "Product",
  "Status",
  "Priority",
  "Who does it",
  "Kind",
  "Size",
  "Due",
  "Milestone",
  "Area",
  "Version",
  "Group",
  "Labels, with commas between",
];

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
  for (const key of ["PDF-4", "PDF-8"]) await request.post("/test/ticket", { data: { key, part: { body: LONG } } });
});

const top = async (at: Locator) => (await at.boundingBox())?.y ?? Number.NaN;
const bottom = async (at: Locator) => {
  const box = await at.boundingBox();
  return box === null ? Number.NaN : box.y + box.height;
};

/** The names the keyboard passes from the title to the description, each once. */
async function tabbed(page: Page): Promise<string[]> {
  await page.getByRole("textbox", { name: "Title" }).focus();
  const passed: string[] = [];
  for (let n = 0; n < 30 && passed.at(-1) !== "Description"; n++) {
    await page.keyboard.press("Tab");
    const name = await page.evaluate(() => {
      const at = document.activeElement as HTMLInputElement;
      return at.getAttribute("aria-label") ?? at.labels?.[0]?.textContent ?? at.textContent ?? "";
    });
    if (passed.at(-1) !== name) passed.push(name);
  }
  return passed;
}

const inOrder = [...CONTROLS.slice(0, 9), "About Saving", ...CONTROLS.slice(9, 10), "About 0.3.0", ...CONTROLS.slice(10), "Description"];

test("A browser test opens a ticket with a long description beside the board and finds every detail above the description, in sight without scrolling, and changes one there.", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/board?product=PDF&ticket=PDF-8");
  const panel = page.getByRole("complementary", { name: "PDF-8" });
  const details = panel.getByRole("region", { name: "Details" });
  const description = panel.getByRole("textbox", { name: "Description" });
  await expect(description).toHaveValue(LONG);

  const every = [...CONTROLS.map((name) => details.getByLabel(name, { exact: true })), details.getByText(/^You, /)];
  for (const detail of every) {
    await expect(detail).toBeInViewport({ ratio: 1 });
    expect(await bottom(detail)).toBeLessThanOrEqual(await top(description));
  }
  expect(await top(description)).toBeLessThan(900);
  // Two columns.
  expect(await top(details.getByLabel("Priority"))).toBe(await top(details.getByLabel("Status")));
  expect(await panel.evaluate((e) => e.scrollTop)).toBe(0);

  await details.getByLabel("Priority").selectOption("low");
  await page.reload();
  await expect(details.getByLabel("Priority")).toHaveValue("low");

  expect(await tabbed(page)).toEqual(inOrder);
});

test("The same order holds on the full page at 390 pixels wide.", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/ticket/PDF-4");
  const details = page.getByRole("region", { name: "Details" });
  const description = page.getByRole("textbox", { name: "Description" });
  await expect(description).toHaveValue(LONG);

  const order = [
    page.getByRole("textbox", { name: "Title" }),
    details,
    page.getByRole("heading", { name: "What changed" }),
    description,
    page.getByRole("heading", { name: /^Finished when/ }),
  ];
  for (let n = 1; n < order.length; n++) expect(await bottom(order[n - 1] as Locator)).toBeLessThanOrEqual(await top(order[n] as Locator));
  for (const name of CONTROLS) await expect(details.getByLabel(name, { exact: true })).toBeVisible();

  const passed = await tabbed(page);
  expect(passed.filter((name) => name !== "Undo this change")).toEqual(inOrder.map((name) => name.replace("0.3.0", "0.1.0")));
  expect(passed.at(-2)).toBe("Undo this change");
});

test("with two columns the details of the full page stand beside the description, and move up when it narrows", async ({ page }) => {
  await page.goto("/ticket/PDF-4");
  const details = page.getByRole("region", { name: "Details" });
  const description = page.getByRole("textbox", { name: "Description" });
  await expect(description).toHaveValue(LONG);
  expect((await details.boundingBox())?.x).toBeGreaterThan((await description.boundingBox())?.x ?? Number.NaN);
  expect(await top(details)).toBeLessThan(await top(description));

  await page.setViewportSize({ width: 899, height: 800 });
  await expect.poll(async () => (await bottom(details)) <= (await top(description))).toBe(true);
});

for (const [from, to] of [
  [1024, 768],
  [768, 1024],
] as const) {
  test(`labels typed but not saved stay, with the focus, when the full page turns from ${from} to ${to} wide`, async ({ page }) => {
    await page.setViewportSize({ width: from, height: 1792 - from });
    await page.goto("/ticket/PDF-4");
    const labels = page.getByRole("textbox", { name: "Labels, with commas between" });
    const description = page.getByRole("textbox", { name: "Description" });
    await labels.fill("invoices, printing");

    await page.setViewportSize({ width: to, height: 1792 - to });
    await expect(labels).toHaveValue("invoices, printing");
    await expect(labels).toBeFocused();
    await expect(labels).toBeInViewport();

    // Left: saved, and only then do the details take their place in the new layout.
    await page.getByRole("textbox", { name: "Title" }).click();
    const details = page.getByRole("region", { name: "Details" });
    await expect.poll(async () => (await top(details)) < (await top(description))).toBe(true);
    await expect.poll(async () => (await details.boundingBox())?.x ?? 0).toBeGreaterThan(to < 900 ? 0 : 400);
    await page.reload();
    await expect(labels).toHaveValue("invoices, printing");
  });
}

test("labels that were refused stay when the full page narrows, also after the field is left", async ({ page }) => {
  await page.setViewportSize({ width: 1024, height: 768 });
  await page.goto("/ticket/PDF-4");
  const labels = page.getByRole("textbox", { name: "Labels, with commas between" });
  await page.route("**/api/v1/tickets/PDF-4", (route) => (route.request().method() === "PATCH" ? route.abort() : route.fallback()));
  await labels.fill("invoices, printing");
  await page.getByRole("textbox", { name: "Title" }).click();
  await expect(labels).toHaveAttribute("aria-invalid", "true");

  await page.setViewportSize({ width: 768, height: 1024 });
  await page.getByRole("textbox", { name: "Description" }).click();
  await expect(labels).toHaveValue("invoices, printing");
});

test("a ticket moved to another product keeps its old number working", async ({ page }) => {
  await page.goto("/ticket/PDF-4");
  await page.getByLabel("Product", { exact: true }).selectOption("BOOK");
  await page.getByRole("button", { name: "Move ticket" }).click();
  await expect(page).toHaveURL(/\/ticket\/BOOK-\d+$/);
  await expect(page.getByLabel("Details")).toContainText("PDF-4");
  await page.goto("/ticket/PDF-4");
  await expect(page).toHaveURL(/\/ticket\/BOOK-\d+$/);
  // By the old number it takes the places of the product it is in, and none of the one it left.
  expect((await page.request.patch("/api/v1/tickets/PDF-4", { data: { component_id: 2 } })).status()).toBe(404);
  expect((await page.request.patch("/api/v1/tickets/PDF-4", { data: { component_id: 3 } })).ok()).toBe(true);
  await expect(page.getByLabel("Area")).toHaveValue("3");
  // And back, to the number it had, without the two answers from before sending each other around.
  await page.getByLabel("Product", { exact: true }).selectOption("PDF");
  await page.getByRole("button", { name: "Move ticket" }).click();
  await expect(page).toHaveURL(/\/ticket\/PDF-4$/);
});

test("what is typed but not sent stays with a ticket that moves to another product", async ({ page, request }) => {
  const move = async (to: string): Promise<void> => {
    await page.getByLabel("Product", { exact: true }).selectOption(to);
    await page.getByRole("button", { name: "Move ticket" }).click();
    await expect(page).toHaveURL(new RegExp(`/ticket/${to}-\\d+$`));
  };
  const comment = page.getByLabel("A comment for Claude");
  const condition = page.getByLabel("Another thing that must be true");
  const file = page.getByRole("button", { name: "Remove note.txt" });
  await page.goto("/ticket/PDF-4");
  await comment.fill("Please keep the old counting rule");
  await page
    .getByLabel("Add files", { exact: true })
    .and(page.locator("input"))
    .setInputFiles({ name: "note.txt", mimeType: "text/plain", buffer: Buffer.from("note") });
  await page.getByRole("button", { name: "Add a condition" }).click();
  await condition.fill("Blank pages are counted");
  await move("BOOK");
  await expect(comment).toHaveValue("Please keep the old counting rule");
  await expect(file).toBeVisible();
  await expect(condition).toHaveValue("Blank pages are counted");
  await page.reload();
  await expect(comment).toHaveValue("Please keep the old counting rule");
  await expect(file).toBeVisible();

  // Moved somewhere else, such as in another tab: the old address still finds them.
  await request.post("/api/v1/tickets/PDF-4/product", { data: { product: "PDF" } });
  await page.goto("/ticket/PDF-4");
  await expect(comment).toHaveValue("Please keep the old counting rule");
  await expect(file).toBeVisible();

  // A draft saved under the number, as before, is taken over.
  await page.evaluate(() => localStorage.setItem("draft/comment-PDF-12", "From before"));
  await page.goto("/ticket/PDF-12");
  await expect(comment).toHaveValue("From before");
  await move("BOOK");
  await expect(comment).toHaveValue("From before");
});

test("an answer not sent yet stays with a waiting ticket that moves to another product", async ({ page, request }) => {
  await request.post("/test/ticket", { data: { key: "PDF-12", part: { status: "needs_you", assignee: "person" } } });
  await page.goto("/ticket/PDF-12");
  const answer = page.getByLabel("Answer in your own words");
  await answer.fill("The receipt is in the folder");
  await page.getByLabel("Product", { exact: true }).selectOption("BOOK");
  await page.getByRole("button", { name: "Move ticket" }).click();
  await expect(page).toHaveURL(/\/ticket\/BOOK-\d+$/);
  await expect(answer).toHaveValue("The receipt is in the folder");
  await page.reload();
  await expect(answer).toHaveValue("The receipt is in the folder");
});

test("what is typed stays with a ticket moved beside the board, and another ticket opens there at its top", async ({ page, request }) => {
  await request.post("/test/ticket", { data: { key: "PDF-8", part: { body: LONG } } });
  await page.goto("/board?ticket=PDF-4");
  const panel = page.locator(".panel");
  const condition = panel.getByLabel("Another thing that must be true");
  await page.getByRole("button", { name: "Add a condition" }).click();
  await condition.fill("Blank pages are counted");
  await panel.getByLabel("Product", { exact: true }).selectOption("BOOK");
  await page.getByRole("button", { name: "Move ticket" }).click();
  await expect(page).toHaveURL(/ticket=BOOK-\d+$/);
  await expect(condition).toHaveValue("Blank pages are counted");

  await page.goto("/board?ticket=PDF-8");
  await expect(panel).toContainText("Paragraph 40");
  await panel.evaluate((e) => e.scrollTo({ top: e.scrollHeight, behavior: "instant" }));
  await expect.poll(() => panel.evaluate((e) => e.scrollTop)).toBeGreaterThan(100);
  await page.evaluate(() => {
    history.pushState(null, "", "/board?ticket=PDF-4");
    dispatchEvent(new PopStateEvent("popstate"));
  });
  await expect(panel).toContainText("Put the files together into one");
  await expect.poll(() => panel.evaluate((e) => e.scrollTop)).toBe(0);
});
