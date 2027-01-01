import { type APIRequestContext, expect, type Page, test } from "@playwright/test";

interface Seen {
  method: string;
  path: string;
  body: unknown;
}

const seen = async (request: APIRequestContext): Promise<Seen[]> => (await (await request.get("/test/seen")).json()) as Seen[];
/** Alerts that say something: a form keeps an empty one for its refusals. */
const said = (page: Page) => page.getByRole("alert").filter({ hasText: /./ });
/** A column by its name, which on a wide screen ends in how many tickets it holds. */
const column = (page: Page, name: string) => page.getByRole("region", { name: new RegExp(`^${name}( \\d+)?$`) });

test("too small a computer for every product is said where the work is seen", async ({ page, request }) => {
  const words = "This computer can carry only 2 tickets at once, fewer than one for each of your 3 products, so they take turns.";
  await page.goto("/");
  await expect(page.getByText("Your products")).toBeVisible();
  await expect(page.getByText("so they take turns")).toHaveCount(0);
  await request.post("/test/state", { data: { takes_turns: 2 } });
  await expect(page.getByText(words)).toBeVisible();
  await page.goto("/board");
  await expect(page.getByText(words)).toBeVisible();
  await page.goto("/settings/claude");
  await expect(page.getByText("Every product always gets one")).toBeVisible();
});

test("apps that take the room of ready tickets are named where the work is seen", async ({ page, request }) => {
  const words = "Room on this computer is kept for PDF Binder, so fewer tickets are built at once for now.";
  await page.goto("/");
  await expect(page.getByText("Your products")).toBeVisible();
  await expect(page.getByText("Room on this computer")).toHaveCount(0);
  // Said instead of the line about a small computer, which would not be the reason.
  await request.post("/test/state", { data: { apps_in_the_way: ["PDF Binder"], takes_turns: 2 } });
  await expect(page.getByText(words)).toBeVisible();
  await expect(page.getByText("so they take turns")).toHaveCount(0);
  await page.goto("/board");
  await expect(page.getByText(words)).toBeVisible();
});

test("Home says that ready tickets wait for free memory when a number of tickets is set", async ({ page, request }) => {
  const words = "Ready tickets wait until this computer has more free memory.";
  await page.goto("/settings/claude");
  await expect(page.getByText("This is the most at once.")).toBeVisible();
  await page.getByRole("combobox", { name: "Tickets built at once" }).selectOption({ label: "12 tickets" });
  await page.goto("/");
  await expect(page.getByText("Your products")).toBeVisible();
  await expect(page.getByText(words)).toHaveCount(0);
  await request.post("/test/state", { data: { waits_for_memory: true, takes_turns: 2 } });
  await expect(page.getByText(words)).toBeVisible();
  await expect(page.getByText("so they take turns")).toHaveCount(0);
  await request.post("/test/state", { data: { apps_in_the_way: ["PDF Binder"] } });
  await expect(page.getByText(`${words} Room is also kept for PDF Binder.`)).toBeVisible();
  await page.goto("/board");
  await expect(page.getByText(words)).toBeVisible();
});

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

test("a card that is dragged is moved to where it was dropped", async ({ page, request }) => {
  await page.goto("/board?product=PDF");
  const card = page.locator('[data-key="PDF-15"]');
  await card.dragTo(page.locator('[data-key="PDF-12"]'), { targetPosition: { x: 60, y: 4 } });
  await expect(column(page, "To do").locator("[data-key]").nth(1)).toHaveAttribute("data-key", "PDF-15");
  expect(await seen(request)).toEqual([{ method: "POST", path: "/tickets/PDF-15/move", body: { status: "todo", before: "PDF-12" } }]);
});

test("a card can be moved without a mouse, and only to where it may go", async ({ page, request }) => {
  await page.goto("/board?product=PDF");
  await page.getByRole("button", { name: "Move PDF-12" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("menuitem", { name: "Move up" })).toBeFocused();
  await expect(page.getByRole("menuitem", { name: "Move to In progress" })).toHaveCount(0);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(column(page, "To do").locator("[data-key]").nth(2)).toHaveAttribute("data-key", "PDF-12");
  expect(await seen(request)).toEqual([{ method: "POST", path: "/tickets/PDF-12/move", body: { status: "todo", before: "PDF-14" } }]);
});

test("the backlog says when it is being sorted", async ({ page, request }) => {
  await request.post("/test/ticket", { data: { key: "PDF-15", part: { status: "backlog", parked: false } } });
  const { products } = (await (await request.get("/api/v1/state")).json()) as { products: { key: string }[] };
  const sorting = (on: boolean) => request.post("/test/state", { data: { products: products.map((p) => (p.key === "PDF" ? { ...p, sorting: on } : p)) } });
  await page.goto("/board?product=PDF");
  const usual = column(page, "Backlog").getByText("mandalia sorts these and starts what it can.");
  const now = column(page, "Backlog").getByText("Sorting these now.");
  await expect(usual).toBeVisible();
  await sorting(true);
  await expect(column(page, "Backlog").locator('[aria-live="polite"]')).toHaveText("Sorting these now.");
  await expect(usual).toHaveCount(0);
  await sorting(false);
  await expect(usual).toBeVisible();
  await expect(now).toHaveCount(0);
});

test("the open ticket and its highlight follow the address", async ({ page }) => {
  await page.goto("/board?product=PDF");
  const card = page.locator('[data-key="PDF-12"]');
  await card.click({ position: { x: 100, y: 60 } });
  await expect(page).toHaveURL("/board?product=PDF&ticket=PDF-12");
  await expect(page.getByLabel("Title")).toHaveValue("Show how large the finished file will be");
  await expect(card).toHaveClass(/chosen/);
  await page.goBack();
  await expect(page.getByLabel("Title")).toHaveCount(0);
  await expect(card).not.toHaveClass(/chosen/);
  await page.goto("/list?ticket=PDF-12&priority=medium");
  await expect(page.getByRole("row", { name: /PDF-12/ })).toHaveClass(/chosen/);
  await expect(page.getByLabel("Priority", { exact: true }).first()).toHaveValue("medium");
});

test("an interview is answered one question at a time, and an answer can be taken back", async ({ page, request }) => {
  await page.goto("/plan/3");
  await page.getByRole("button", { name: /It learns from when I water/ }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(/other people in your home/);
  await page.getByRole("link", { name: "Back to the question before" }).click();
  await page.getByLabel("Something else").fill("Ask me every Sunday");
  await page.getByRole("button", { name: "Answer with this" }).click();
  await page.getByRole("button", { name: /Only me/ }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Thinking about what you said");
  await expect(page.getByText(/Working out the plan/)).toBeVisible();
  expect((await seen(request)).map((s) => s.body)).toEqual([
    { item: 32, answer: "It learns from when I water" },
    { item: 32, answer: "Ask me every Sunday" },
    { item: 33, answer: "Only me" },
  ]);
});

test("words typed over a ticket that changed meanwhile are neither lost nor forced", async ({ page, request }) => {
  await page.goto("/ticket/PDF-12");
  const title = page.getByLabel("Title");
  await title.fill("Say how large it will be");
  await request.post("/test/ticket", { data: { key: "PDF-12", part: { title: "Show the size before saving" } } });
  await expect(page.getByText("Changed the title")).toHaveCount(0);
  await title.blur();
  await expect(said(page)).toContainText("Show the size before saving");
  await expect(title).toHaveValue("Say how large it will be");
  await page.getByRole("button", { name: "Use my change" }).click();
  await expect(said(page)).toHaveCount(0);
  await page.reload();
  await expect(title).toHaveValue("Say how large it will be");
});

test("chosen tickets change together, and hidden ones are left alone", async ({ page, request }) => {
  await page.goto("/list?product=PDF");
  await page.getByLabel("Choose PDF-12").check();
  await page.getByLabel("Choose PDF-13").check();
  await page.getByLabel("Choose PDF-16").check();
  await page.getByLabel("Priority", { exact: true }).selectOption("medium");
  await expect(page.getByText("2 tickets chosen")).toBeVisible();
  await page.getByLabel("Set priority").selectOption("high");
  await expect
    .poll(() => seen(request))
    .toEqual([{ method: "POST", path: "/tickets/bulk", body: { tickets: ["PDF-12", "PDF-13"], edit: { priority: "high" } } }]);
});

test("when the engine stops answering the page says since when, and recovers by itself", async ({ page, request }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "PDF Binder" })).toBeVisible();
  await request.post("/test/mode", { data: { mode: "down" } });
  await expect(said(page)).toContainText("mandalia has not answered since");
  await expect(page.getByRole("heading", { name: "PDF Binder" })).toBeVisible();
  await request.post("/test/mode", { data: { mode: "up" } });
  await expect(said(page)).toHaveCount(0, { timeout: 15_000 });
});

test("setup goes from terms to sign-in to the first idea", async ({ page, request }) => {
  await request.post("/test/state", {
    data: { settings: { setup_done: false, terms_accepted_at: null }, claude: { signed_in: false, checked: true, ends_at: null } },
  });
  await page.goto("/");
  await page.getByRole("button", { name: "Start using mandalia" }).click();
  await expect(page.locator(".toast")).toContainText("Agree to Anthropic’s terms first.");
  await page.getByRole("button", { name: "I agree" }).click();
  await page.getByRole("button", { name: "Sign in to Claude" }).click();
  await page.getByLabel(/Paste it here/).fill("abc");
  await page.getByRole("button", { name: "Finish signing in" }).click();
  await expect(page.getByText("Claude is signed in.")).toBeVisible();
  await page.getByRole("button", { name: "Start using mandalia" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(/What do you want to make/);
});

test("a published artifact can be published as a new page", async ({ page, request }) => {
  await request.post("/test/artifact", { data: { key: "PDF" } });
  await page.goto("/products/BOOK/how-it-runs");
  await expect(page.getByRole("button", { name: "Publish it", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Publish as a new page" })).toHaveCount(0);

  await page.goto("/products/PDF/how-it-runs");
  await expect(page.getByRole("button", { name: "Publish it again" })).toBeVisible();
  await page.getByRole("button", { name: "Publish as a new page" }).click();
  await expect(page.getByRole("heading", { name: "Publish PDF Binder as a new page?" })).toBeVisible();
  expect(await seen(request)).toContainEqual({ method: "POST", path: "/products/PDF/publish", body: { new_page: true } });
  expect((await seen(request)).filter((s) => s.path.startsWith("/questions/"))).toEqual([]);
});

test("a_newer_version_is_installed_from_the_settings", async ({ page, request }) => {
  test.setTimeout(60_000);
  const step = (state: string, more: Record<string, unknown> = {}) =>
    request.post("/test/state", {
      data: { updating: { state, version: "1.1.0", since: new Date().toISOString(), backup: null, message: null, ...more } },
    });
  const line = page.getByRole("region", { name: "Updating" });
  const install = page.getByRole("button", { name: "Install it" });
  // Asked in the middle of loading, the page is gone: not yet.
  const loadedAnew = () => page.evaluate(() => !("before" in window)).catch(() => false);

  /** Looks, installs with one press and takes mandalia away until it has ended as `how`. */
  const run = async (how: string, more: Record<string, unknown> = {}): Promise<void> => {
    await page.goto("/settings/backups");
    await page.getByRole("button", { name: "Look for a newer version" }).click();
    await expect(page.getByText("Version 1.1.0 is out.")).toBeVisible();
    await expect(page.getByText("Plans are written faster.")).toBeVisible();
    await expect(page.getByText("mandalia is then away for about a minute.")).toBeVisible();
    await install.click();
    await expect(line).toContainText("Downloading version 1.1.0");
    await expect(install).toHaveCount(0);
    await step("backing_up");
    await expect(line).toContainText("Making a backup first");
    await step("installing", { backup: "mandalia-now.tar.gz" });
    await expect(line).toContainText("Installing version 1.1.0");
    await expect(line).toContainText("away for about a minute");
    await expect(line).toContainText("mandalia-now.tar.gz");
    await page.evaluate(() => Object.assign(window, { before: true }));
    await request.post("/test/mode", { data: { mode: "down" } });
    await expect(said(page)).toContainText("mandalia has not answered since");
    await step(how, more);
    await request.post("/test/mode", { data: { mode: "up" } });
    await expect.poll(loadedAnew, { timeout: 15_000 }).toBe(true);
  };

  await run("done");
  await expect(line).toContainText("You now have version 1.1.0.");
  await line.getByRole("button", { name: "Close" }).click();
  await expect(line).toHaveCount(0);

  const why = "It did not start, so the one before was put back. Nothing was lost.";
  await run("failed", { message: why });
  await expect(line).toContainText("Version 1.1.0 was not installed.");
  await expect(line).toContainText(why);

  expect((await seen(request)).map((s) => `${s.method} ${s.path}`)).toEqual(["POST /update", "DELETE /update", "POST /update"]);
});

test("a review shows its pictures with what they prove", async ({ page }) => {
  const proven = ["The finished file shows 1, 2, 3 at the bottom of its pages.", "The number does not cover anything on the page."];
  await page.goto("/board?product=PDF&ticket=PDF-8");
  const panel = page.getByRole("complementary", { name: "PDF-8" });
  const files = panel.locator("section", { has: page.getByRole("heading", { name: "Files" }) });
  await expect(files.getByRole("listitem")).toHaveCount(1);
  await expect(files).toContainText("example from the office.pdf");

  await panel.getByRole("heading", { name: "How it was made" }).click();
  const steps = panel.locator(".step");
  await expect(steps.first()).toContainText("with Sonnet 5.6 and 3 helpers");
  await expect(steps.filter({ hasText: "It did not show what it saw." }).getByRole("img")).toHaveCount(0);
  const review = steps.filter({ hasText: "sits on top of the text" });
  await expect(review.getByRole("figure")).toHaveText(proven);
  for (const text of proven) {
    const small = review.getByRole("img", { name: `What the review saw: ${text}` });
    await small.scrollIntoViewIfNeeded();
    await expect.poll(() => small.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBeGreaterThan(0);
  }

  const open = review.getByRole("button", { name: `What the review saw: ${proven[1]}` });
  await open.click();
  const large = page.getByRole("dialog");
  await expect(large.getByRole("img", { name: `What the review saw: ${proven[1]}` })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(large).toHaveCount(0);
  await expect(panel).toBeVisible();
  await expect(page).toHaveURL("/board?product=PDF&ticket=PDF-8");

  await open.click();
  await large.getByRole("button", { name: "Close" }).click();
  await expect(large).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(panel).toHaveCount(0);
});

test("a product is renamed where the list of products names it", async ({ page, request }) => {
  await page.goto("/products/PDF/how-it-runs");
  await page.getByRole("button", { name: "Rename" }).click();
  await page.getByLabel("Name of the product").fill("PDF Joiner");
  await page.getByRole("button", { name: "Continue" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Rename" }).click();
  await expect(page.getByRole("heading", { name: "PDF Joiner", exact: true })).toBeVisible();
  expect(await seen(request)).toEqual([{ method: "PATCH", path: "/products/PDF", body: { name: "PDF Joiner", address: "pdf-joiner" } }]);
});

test("a ticket that can never start says so", async ({ page, request }) => {
  const words = "This cannot start: nothing under Finished when can be tried. Add something to see on screen.";
  await page.goto("/board?product=PDF&ticket=PDF-12");
  const card = page.locator('[data-key="PDF-12"]');
  await expect(page.getByLabel("Title")).toHaveValue("Show how large the finished file will be");
  await expect(page.getByText(words)).toHaveCount(0);

  const criteria = [{ kind: "judgement", text: "It looks calm.", run: null }];
  await request.post("/test/ticket", { data: { key: "PDF-12", part: { criteria, cannot_start: true } } });
  await expect(card.getByText(words)).toBeVisible();
  await expect(page.locator(".ticket").getByText(words)).toBeVisible();
  // Only on the ticket it is true of.
  await expect(page.getByText(words)).toHaveCount(2);

  await request.post("/test/ticket", { data: { key: "PDF-12", part: { cannot_start: false } } });
  await expect(page.getByText(words)).toHaveCount(0);
});

test("the column tabs of a narrow screen keep the space before their number", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 800 });
  await page.goto("/board?product=PDF");
  const tabs = page.locator(".column-ways .way");
  await expect(tabs.first()).toBeVisible();
  for (const text of await tabs.allInnerTexts()) expect(text).toMatch(/^\D+ \d+$/);
});

test("the list says when a ticket can never start", async ({ page, request }) => {
  const words = "This cannot start: nothing under Finished when can be tried. Add something to see on screen.";
  const row = (key: string) => page.getByRole("row").filter({ has: page.getByRole("cell", { name: key, exact: true }) });
  const set = (key: string, cannot_start: boolean) => request.post("/test/ticket", { data: { key, part: { cannot_start } } });
  await page.goto("/list?product=PDF");
  await expect(row("PDF-12")).toBeVisible();
  await expect(page.getByText(words)).toHaveCount(0);

  await set("PDF-12", true);
  await expect(row("PDF-12").getByText(words)).toBeVisible();
  await expect(page.getByText(words)).toHaveCount(1);
  // Not part of the link to the ticket.
  await expect(row("PDF-12").getByRole("link", { name: "Show how large the finished file will be", exact: true })).toBeVisible();

  await set("PDF-13", true);
  await expect(row("PDF-13").getByText(words)).toBeVisible();
  await expect(row("PDF-13").getByText("Waits for PDF-8 and PDF-9")).toBeVisible();
  await expect(page.getByText(words)).toHaveCount(2);

  await set("PDF-12", false);
  await set("PDF-13", false);
  await expect(page.getByText(words)).toHaveCount(0);
});

test("stopping or removing a product that others use says which", async ({ page }) => {
  await page.goto("/products/PDF/how-it-runs");
  await expect(page.getByText("Book Club Votes uses PDF Binder and will not reach it any more.")).toBeVisible();
  await page.goto("/");
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(page.locator(".toast")).toContainText("Book Club Votes uses PDF Binder and cannot reach it until PDF Binder is started again.");
});

test("the sources of a product are added and removed in its settings", async ({ page, request }) => {
  await page.goto("/products/PDF/how-it-runs");
  const name = page.getByLabel("Name of the site");
  const purpose = page.getByLabel("What it is for");
  const add = page.getByRole("button", { name: "Add site" });
  // In sight, not only there for a screen reader.
  const label = page.getByText("What it is for", { exact: true });
  expect((await label.boundingBox())?.width).toBeGreaterThan(20);

  await name.fill("https://open-meteo.com/");
  await purpose.fill("It reads the weather.");
  await add.click();
  await expect(page.locator(".toast")).toContainText(
    '"https://open-meteo.com/" is not a site\'s name. Write only the name, in small letters, such as example.com',
  );
  await expect(name).toHaveValue("https://open-meteo.com/");

  await name.fill(" Open-Meteo.com ");
  await add.click();
  const remove = page.getByRole("button", { name: "Remove open-meteo.com" });
  await expect(remove).toBeVisible();
  await expect(page.getByRole("listitem").filter({ has: remove })).toContainText("It reads the weather.");
  await expect(name).toHaveValue("");
  await expect(page.getByText("the finished product cannot reach these sites")).toBeVisible();

  await remove.click();
  await expect(remove).toHaveCount(0);
  await expect(page.getByText("the finished product cannot reach these sites")).toHaveCount(0);
  expect((await seen(request)).map((s) => `${s.method} ${s.path}`)).toEqual([
    "POST /products/PDF/sources",
    "POST /products/PDF/sources",
    "DELETE /products/PDF/sources/open-meteo.com",
  ]);
});

test("a product shows its libraries, and a library shows who uses it", async ({ page }) => {
  await page.goto("/products/PDF/how-it-runs");
  const used = page.getByRole("list", { name: "It uses" });
  await expect(used.getByRole("listitem")).toContainText("0.2.0, the newest");

  await used.getByRole("link").click();
  const by = page.getByRole("list", { name: "Products" });
  const rows = by.locator(":scope > li");
  await expect(rows).toHaveCount(2);
  const clean = rows.filter({ hasText: "PDF Binder" });
  await expect(clean).toContainText("0.2.0, the newest");
  await expect(clean).toContainText("No parts of its own that");
  await expect(clean).toContainText("a book cover turns like a page");
  const left = rows.filter({ hasText: "3 parts of its own that" });
  await expect(left).toContainText("Has a copy of it, which gets no newer versions");
  await expect(left.getByRole("link", { name: /-1$/ })).toBeVisible();
  await expect(page.getByText("They keep the version they have and go on working.")).toBeVisible();
});
