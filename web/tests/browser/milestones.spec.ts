import { type APIRequestContext, expect, type Page, test } from "@playwright/test";
// Not the library's index: that brings its style sheets, which a test cannot load.
import { lookChoices } from "../../node_modules/petal/ui/look.js";

test.beforeEach(async ({ request }) => {
  await request.post("/test/reset", { data: {} });
});

const PAGE = "/products/PDF/milestones";
const row = (page: Page, name: string) => page.getByRole("list", { name: "Milestones" }).getByRole("listitem", { name, exact: true });
const loose = (page: Page) => page.getByRole("region", { name: "In no milestone" });

async function add(request: APIRequestContext, title: string): Promise<string> {
  const made = await (await request.post("/api/v1/tickets", { data: { product: "PDF", title, estimate: 3 } })).json();
  // Taken out again, as the made-up server fills in what is empty.
  await request.patch(`/api/v1/tickets/${made.key}`, { data: { milestone_id: null } });
  return made.key;
}

async function make(page: Page, name: string): Promise<void> {
  await page.getByRole("textbox", { name: "Name of a new milestone" }).fill(name);
  await page.getByRole("button", { name: "Add milestone" }).click();
  await expect(row(page, name)).toBeVisible();
}

test("A browser test makes a milestone, puts two tickets in, opens it, and finds its progress change when one is done.", async ({ page, request }) => {
  const first = await add(request, "Print the finished file");
  const second = await add(request, "Send it by mail");
  await page.goto(PAGE);
  await make(page, "Sharing");
  await expect(row(page, "Sharing")).toContainText("No tickets yet");

  for (const key of [first, second])
    await loose(page)
      .getByRole("checkbox", { name: `Choose ${key}` })
      .check();
  await loose(page).getByRole("combobox", { name: "Into" }).selectOption({ label: "Sharing" });
  await loose(page).getByRole("button", { name: "Put 2 tickets in" }).click();
  const sharing = row(page, "Sharing");
  await expect(sharing).toContainText("Tickets: 0 done, 0 being built, 2 not started. Points: 0 done, 0 being built, 6 not started.");

  // Opened when it was made: its tickets stand by state, and one opens beside it.
  await expect(sharing.getByRole("list", { name: "To do" }).getByRole("listitem")).toHaveCount(2);
  await sharing.getByRole("link", { name: "Print the finished file" }).click();
  await expect(page.getByRole("complementary", { name: first })).toBeVisible();
  await expect(sharing.getByRole("list", { name: "To do" })).toBeVisible();

  await request.post("/test/ticket", { data: { key: first, part: { status: "done", resolution: "done", closed_at: new Date().toISOString() } } });
  await expect(sharing).toContainText("Tickets: 1 done, 0 being built, 1 not started. Points: 3 done, 0 being built, 3 not started.");
  await expect(sharing.getByRole("list", { name: "Done" }).getByRole("listitem")).toHaveCount(1);
});

test("its last ticket finishes a milestone, which moves to Finished, and a ticket put in opens it again", async ({ page, request }) => {
  await page.goto(PAGE);
  await expect(page.getByText("Finished 1", { exact: true })).toBeVisible();
  const left = await add(request, "One more thing");
  await make(page, "Small step");
  await loose(page)
    .getByRole("checkbox", { name: `Choose ${left}` })
    .check();
  await loose(page).getByRole("combobox", { name: "Into" }).selectOption({ label: "Small step" });
  await loose(page).getByRole("button", { name: "Put 1 ticket in" }).click();
  await expect(row(page, "Small step")).toContainText("1 not started");
  await request.post("/test/ticket", { data: { key: left, part: { status: "done", resolution: "done", closed_at: new Date().toISOString() } } });
  await expect(row(page, "Small step")).toHaveCount(0);
  await expect(page.getByText("Finished 2", { exact: true })).toBeVisible();

  // Its own choice in the ticket stays the same choice.
  const other = await add(request, "And another");
  await page.goto(`${PAGE}?ticket=${other}`);
  await page.getByRole("complementary", { name: other }).getByRole("combobox", { name: "Milestone" }).selectOption({ label: "Small step (finished)" });
  await expect(row(page, "Small step")).toContainText("Going on");
});

test("tickets are dragged into a milestone and out again, and milestones are put in order", async ({ page, request }) => {
  // Both ends of a drag in sight: the made-up mouse does not scroll on the way.
  await page.setViewportSize({ width: 1280, height: 2600 });
  const key = await add(request, "Drag me");
  await page.goto(PAGE);
  await make(page, "Later");
  await loose(page).getByRole("listitem").filter({ hasText: "Drag me" }).dragTo(row(page, "Finishing touches"));
  await expect(loose(page).getByText("Drag me")).toHaveCount(0);
  await row(page, "Finishing touches").getByRole("link", { name: "Finishing touches" }).click();
  await row(page, "Finishing touches").getByRole("listitem").filter({ hasText: key }).dragTo(loose(page));
  await expect(loose(page).getByText("Drag me")).toBeVisible();

  const names = page.getByRole("list", { name: "Milestones" }).getByRole("heading", { level: 3 });
  await expect(names).toHaveText(["Finishing touches", "Later"]);
  await page.getByRole("button", { name: "More for Later" }).click();
  await page.getByRole("menuitem", { name: "Move up" }).click();
  await expect(names).toHaveText(["Later", "Finishing touches"]);
  await expect(row(page, "Later")).toContainText("Next");
});

test("removing or finishing one with open tickets asks where they go", async ({ page }) => {
  await page.goto(PAGE);
  await make(page, "Later");
  await page.getByRole("button", { name: "More for Finishing touches" }).click();
  await page.getByRole("menuitem", { name: "Finish it…" }).click();
  const finish = page.getByRole("dialog", { name: "Finish “Finishing touches”" });
  await finish.getByRole("button", { name: "Cancel" }).click();
  await expect(finish).toBeHidden();

  await page.getByRole("button", { name: "More for Finishing touches" }).click();
  await page.getByRole("menuitem", { name: "Remove…" }).click();
  const remove = page.getByRole("dialog", { name: "Remove “Finishing touches”" });
  await remove.getByRole("combobox").selectOption({ label: "Later" });
  await remove.getByRole("button", { name: "Remove milestone" }).click({ delay: 1300 });
  await expect(row(page, "Finishing touches")).toHaveCount(0);
  await expect(row(page, "Later")).toContainText("Tickets: 0 done");
  await expect(row(page, "Later")).not.toContainText("No tickets yet");

  // One without open tickets goes on a held press, and what was in it stays out of the others.
  await page.getByText("Finished 1", { exact: true }).click();
  await page.getByRole("button", { name: "More for Put files together" }).click();
  await page.getByRole("menuitem", { name: "Remove" }).click({ delay: 1300 });
  await expect(page.getByText("Finished 1", { exact: true })).toHaveCount(0);
});

test("an open milestone leads to the board, the list, the timeline and the reports with itself as the filter", async ({ page }) => {
  for (const [name, path] of [
    ["Board", "board"],
    ["List", "list"],
    ["Timeline", "timeline"],
    ["Reports", "reports"],
  ] as const) {
    await page.goto(`${PAGE}?open=12`);
    await row(page, "Finishing touches").getByRole("link", { name, exact: true }).click();
    await expect(page).toHaveURL(`/${path}?product=PDF&milestone=12`);
    await expect(page.getByRole("combobox", { name: "Milestone" })).toHaveValue("12");
  }
});

test("a day typed into a milestone is saved when the field is left, and half a date keeps the day before", async ({ page }) => {
  await page.goto(`${PAGE}?open=12`);
  const last = row(page, "Finishing touches").getByLabel("Last day");
  const sent: unknown[] = [];
  page.on("request", (r) => {
    if (r.method() === "PATCH") sent.push(r.postDataJSON());
  });
  await last.fill("2027-01-20");
  await expect.poll(() => sent).toEqual([{ due_on: "2027-01-20" }]);

  // A new month: incomplete after the first key.
  await last.focus();
  await page.keyboard.type("05", { delay: 100 });
  await last.blur();
  await expect(last).toHaveValue("2027-05-20");
  await expect.poll(() => sent.slice(1)).toEqual([{ due_on: "2027-05-20" }]);

  // A whole date, key by key: no year on the way is sent.
  await page.getByRole("textbox", { name: "Name of a new milestone" }).focus();
  await last.focus();
  await page.keyboard.type("02032027", { delay: 100 });
  await page.keyboard.press("Enter");
  await expect.poll(() => sent.slice(2)).toEqual([{ due_on: "2027-02-03" }]);

  // Half a date, then away.
  await last.blur();
  await last.focus();
  await page.keyboard.press("Delete");
  await last.blur();
  await expect(last).toHaveValue("2027-02-03");
  await expect(row(page, "Finishing touches")).toContainText("Not a whole date");
  expect(sent).toHaveLength(3);

  // Emptied, every part of it.
  await last.focus();
  for (const key of ["Delete", "Tab", "Delete", "Tab", "Delete"]) await page.keyboard.press(key);
  await last.blur();
  await expect.poll(() => sent.slice(3)).toEqual([{ due_on: null }]);
  await expect(last).toHaveValue("");
});

test("a day that could not be saved gives way to the day before and says why", async ({ page }) => {
  await page.goto(`${PAGE}?open=12`);
  const last = row(page, "Finishing touches").getByLabel("Last day");
  const before = await last.inputValue();
  await page.route("**/api/v1/milestones/12", (route) => route.fulfill({ status: 409, json: { message: "That day could not be saved." } }));
  await last.fill("2027-01-20");
  await last.press("Enter");
  await expect(page.getByText("That day could not be saved.")).toBeVisible();
  await expect(last).toHaveValue(before);
});

test("in every color set, by day and by lamplight, done stands out more in the bar than being built", async ({ page }) => {
  await page.goto(PAGE);
  await expect(row(page, "Finishing touches")).toBeVisible();
  const faint = await page.evaluate((themes) => {
    const root = document.documentElement;
    const light = (color: string): number => {
      const [r = 0, g = 0, b = 0] = (color.match(/\d+/g) ?? []).map((v) => (Number(v) / 255) ** 2.2);
      return 0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05;
    };
    const apart = (a: number, b: number) => Math.max(a, b) / Math.min(a, b);
    const of = (selector: string) => light(getComputedStyle(document.querySelector(selector) as Element).backgroundColor);
    const bad: string[] = [];
    for (const colors of themes)
      for (const day of ["day", "lamplight"]) {
        root.dataset.colors = colors;
        root.dataset.light = day;
        const probe = document.body.appendChild(document.createElement("i"));
        probe.style.background = "var(--ground)";
        const ground = light(getComputedStyle(probe).backgroundColor);
        probe.remove();
        const done = of(".milestone-bar .done");
        const building = of(".milestone-bar .building");
        const track = of(".milestone-bar");
        if (apart(done, building) < 2 || apart(building, track) < 1.5 || apart(done, ground) <= apart(building, ground)) bad.push(`${colors} ${day}`);
      }
    return bad;
  }, Object.keys(lookChoices.colors));
  expect(faint).toEqual([]);
});
