import { expect, type Page, test } from "@playwright/test";
import { lookChoices } from "../../node_modules/petal/ui/look.js";
import type { ProductDetail } from "../../src/api/shapes.ts";
import type { Ticket } from "../../src/api/types/Ticket.ts";
import { rest, steps, there } from "./to-top.ts";

test.beforeEach(async ({ page, request }) => {
  await request.post("/test/reset", { data: {} });
  await page.goto("/timeline?product=PDF");
});

const end = (page: Page) => page.getByRole("button", { name: /^Last day of Finishing touches/ });

test("A browser test moves a milestone's end and takes it back, and finds a ticket by pointing.", async ({ page }) => {
  // In weeks the whole milestone is in sight.
  await page.getByRole("radio", { name: "Weeks" }).check();
  const before = await end(page).getAttribute("aria-label");
  const box = (await end(page).boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + 90, y, { steps: 5 });
  await page.mouse.up();
  await expect(page.getByText(/Finishing touches now ends/)).toBeVisible();
  await expect(end(page)).not.toHaveAttribute("aria-label", before ?? "");
  await page.reload();
  await expect(end(page)).not.toHaveAttribute("aria-label", before ?? "");

  // By keyboard, a day, and back.
  const moved = await end(page).getAttribute("aria-label");
  await end(page).press("ArrowLeft");
  await expect(end(page)).not.toHaveAttribute("aria-label", moved ?? "");
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(end(page)).toHaveAttribute("aria-label", moved ?? "");
  await expect(page.getByRole("button", { name: "Undo" })).toHaveCount(0);

  await page.locator('[data-bar="PDF-8"]').hover();
  await expect(page.getByRole("tooltip")).toContainText(/Add page numbers to the finished file\. In progress\. Size 3\. Begun .+\. Expected/);
  // Only its own lines show, and the rest steps back.
  await expect(page.locator(".tl-waits path").first()).toBeAttached();
  await expect(page.locator('.tl-row.back[data-key="PDF-12"]')).toBeAttached();
  await page.getByRole("heading", { name: "Timeline" }).hover({ force: true });
  await page.mouse.move(5, 5);
  await expect(page.locator(".tl-waits path")).toHaveCount(0);
});

test("the timeline moves by wheel, drag and keys, goes back to today, and remembers its zoom", async ({ page }) => {
  const today = page.locator(".tl-today-word");
  const place = async (): Promise<number> => (await today.boundingBox())?.x ?? -1;
  const start = await place();
  const track = (await page.locator(".time-head .tl-track").boundingBox()) ?? { x: 0, y: 0, width: 0, height: 0 };
  await page.mouse.move(track.x + 100, track.y + 10);
  await page.mouse.wheel(0, 80);
  await expect.poll(place).toBeCloseTo(start - 80, 0);
  await page.mouse.down();
  await page.mouse.move(track.x + 160, track.y + 10, { steps: 4 });
  await page.mouse.up();
  await expect.poll(place).toBeCloseTo(start - 20, 0);
  await page.getByRole("group", { name: /^Timeline/ }).press("ArrowLeft");
  await expect.poll(place).toBeGreaterThan(start);
  await page.getByRole("button", { name: "Today", exact: true }).click();
  await expect.poll(place).toBeCloseTo(start, 0);

  await page.getByRole("radio", { name: "Hours" }).check();
  await page.reload();
  await expect(page.getByRole("radio", { name: "Hours" })).toBeChecked();
});

test("finished milestones start folded, and all products are one row each until opened", async ({ page }) => {
  const finished = page.getByRole("button", { name: "Put files together" });
  await expect(finished).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("link", { name: "Read PDF files that are dropped on the page" })).toHaveCount(0);
  await finished.click();
  await expect(page.getByRole("link", { name: "Read PDF files that are dropped on the page" })).toBeVisible();

  await page.goto("/timeline");
  await expect(page.getByRole("button", { name: "Finishing touches" })).toHaveCount(0);
  await page.getByRole("button", { name: "Open PDF Binder" }).click();
  await expect(page.getByRole("button", { name: "Finishing touches" })).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByRole("button", { name: "The first vote" })).toHaveCount(0);
});

test("a ticket is expected at the same time whatever filter or search is on", async ({ page }) => {
  const expected = async (query: string): Promise<string | null> => {
    await page.goto(`/timeline?product=PDF${query}`);
    const link = page.getByRole("link", { name: "Protect the finished file with a password" });
    await expect(link).toBeVisible();
    // The name itself says when: without those words three empty answers would agree and prove nothing.
    await expect(link).toHaveAttribute("aria-description", /Expected .+, an estimate/);
    return ((await link.getAttribute("aria-description")) ?? "").replace(/^.*Expected /, "");
  };
  const unfiltered = await expected("");
  expect(await expected("&q=password")).toBe(unfiltered);
  expect(await expected("&milestone=12")).toBe(unfiltered);
});

test("Undo goes back to the first day when the end is moved faster than it is saved", async ({ page }) => {
  await page.route("**/api/v1/milestones/*", async (route) => {
    await new Promise((done) => setTimeout(done, 250));
    await route.continue();
  });
  await page.getByRole("radio", { name: "Weeks" }).check();
  const before = (await end(page).getAttribute("aria-label")) ?? "";
  for (let press = 0; press < 5; press++) await end(page).press("ArrowRight", { delay: 30 });
  const moved = (await end(page).getAttribute("aria-label")) ?? "";
  expect(moved).not.toBe(before);
  // Every press counts, also after the answers have come.
  await page.waitForTimeout(1200);
  await expect(end(page)).toHaveAttribute("aria-label", moved);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByRole("button", { name: "Undo" })).toHaveCount(0);
  await expect(end(page)).toHaveAttribute("aria-label", before);
  await page.reload();
  await expect(end(page)).toHaveAttribute("aria-label", before);
});

/** At 390 by 844: four milestones, 70 tickets done within three days and 13 open, 4 of them being built, with long names. */
async function realShape(page: Page): Promise<void> {
  await page.setViewportSize({ width: 390, height: 844 });
  const all: Ticket[] = await (await page.request.get("/api/v1/tickets?product=PDF")).json();
  const detail: ProductDetail = await (await page.request.get("/api/v1/products/PDF")).json();
  const [like, milestone] = [all.find((t) => t.status === "todo" && t.type !== "epic"), detail.milestones[0]];
  if (like === undefined || milestone === undefined) throw new Error("The stand-in has no ticket or milestone to go by.");
  const ago = (hours: number): string => new Date(Date.now() - hours * 3_600_000).toISOString();
  const tickets = Array.from({ length: 83 }, (_, i) => {
    const done = i < 70;
    const building = !done && i < 74;
    const milestone_id = done ? 1 + Math.floor(i / 24) : i < 79 ? 3 : 4;
    const started_at = done ? ago(73 - i) : building ? ago(1) : null;
    const status = done ? "done" : building ? "in_progress" : "todo";
    // Names as long as real ones, which wrap on a phone.
    const title = `Ticket ${i} changes how the finished file is put together, and says so on the page`;
    const part = { title, id: 900 + i, key: `PDF-${900 + i}`, rank: i, milestone_id, started_at, closed_at: done ? ago(72 - i) : null };
    return { ...like, ...part, status, resolution: done ? "done" : null, waits_for: [], due_on: null };
  });
  const milestones = (["finished", "finished", "going_on", "not_started"] as const).map((state, i) => ({
    ...milestone,
    id: i + 1,
    name: `Step ${i + 1}`,
    state,
    starts_on: null,
    due_on: null,
    finished_at: state === "finished" ? ago(40 - i) : null,
  }));
  await page.route("**/api/v1/tickets?*", (route) => route.fulfill({ json: tickets }));
  await page.route("**/api/v1/products/PDF", (route) => route.fulfill({ json: { ...detail, milestones } }));
  await page.goto("/timeline?product=PDF");
}

test("on a phone the finished tickets are drawn, and what comes next is in sight", async ({ page }) => {
  await realShape(page);

  const finished = page.locator(".done-row [data-bar]").last();
  await expect(finished).toBeInViewport({ ratio: 1 });
  expect((await finished.boundingBox())?.height).toBeGreaterThan(0);
  await expect(page.locator(".tl-bar.next").first()).toBeInViewport({ ratio: 1 });
  await expect(page.getByRole("button", { name: /Step 4$/ })).toBeInViewport({ ratio: 1 });
  await expect(page.locator(".tl-row.group .tl-milestone").last()).toBeInViewport({ ratio: 1 });
});

test("on a phone the timeline keeps its full width until it is long, and then leaves room for the way back to the top", async ({ page }) => {
  test.setTimeout(60_000);
  await realShape(page);
  const chart = page.locator(".tl-chart");
  const button = page.getByRole("button", { name: "Back to top", exact: true });
  const widths = () =>
    chart.evaluate((e) => ({
      chart: e.getBoundingClientRect().width,
      tracks: [...e.querySelectorAll(".tl-track")].filter((t) => t.checkVisibility()).map((t) => t.getBoundingClientRect().width),
    }));

  // Short: nothing is kept free, and the last milestone's row is in the first view.
  await expect(page.locator(".tl-row.group .tl-milestone").last()).toBeInViewport({ ratio: 1 });
  await expect(chart).not.toHaveClass(/to-top-strip/);
  const first = await widths();
  expect(new Set(first.tracks)).toEqual(new Set([first.chart]));
  expect(await rest(page)).toBeLessThan(844);

  // Long, with a finished milestone opened: a strip beside every drawing, the axis among them, and the button in it.
  await page.getByRole("button", { name: /Step 1$/ }).click();
  await expect(chart).toHaveClass(/to-top-strip/);
  const long = await widths();
  expect(new Set(long.tracks).size).toBe(1);
  expect(long.tracks[0]).toBeLessThanOrEqual(first.chart - 44);
  const end = await rest(page);
  expect(end).toBeGreaterThan(2 * 844);
  for (const y of steps(845, end, 24)) await there(page, button, y, `at ${y} of ${end}`);

  // Folded again it is short, and has its full width back.
  await button.click();
  await expect.poll(() => page.evaluate(() => scrollY)).toBe(0);
  await page.getByRole("button", { name: /Step 1$/ }).click();
  await expect(page.locator(".tl-row.group .tl-milestone").last()).toBeInViewport({ ratio: 1 });
  await expect(chart).not.toHaveClass(/to-top-strip/);
});

test("on a phone no word of the zoom and Today is broken, in every typeface and size", async ({ page }) => {
  test.setTimeout(60_000);
  for (const typefaces of Object.keys(lookChoices.type))
    for (const text_size of Object.keys(lookChoices.size)) {
      await page.request.post("/test/state", { data: { settings: { typefaces, text_size } } });
      for (const width of [390, 360, 320]) {
        await page.setViewportSize({ width, height: 844 });
        await page.goto("/timeline?product=PDF");
        await expect(page.locator("html")).toHaveAttribute("data-type", typefaces);
        await expect(page.getByRole("radio", { name: "Hours" })).toBeVisible();
        const measured = await page.locator(".tl-tools").evaluate(async (tools) => {
          await document.fonts.ready;
          const lines: string[] = [];
          const words = document.createTreeWalker(tools, NodeFilter.SHOW_TEXT);
          for (let word = words.nextNode(); word !== null; word = words.nextNode()) {
            const range = document.createRange();
            range.selectNodeContents(word);
            if (word.parentElement?.closest("legend") === null) lines.push(`${word.textContent} ${range.getClientRects().length}`);
          }
          const right = Math.max(...[...tools.querySelectorAll(".radio, .button")].map((part) => part.getBoundingClientRect().right));
          return { lines, right };
        });
        const look = `${typefaces} ${text_size} ${width}`;
        expect(measured.lines, look).toEqual(["Hours 1", "Days 1", "Weeks 1", "Today 1"]);
        expect(measured.right, look).toBeLessThanOrEqual(width);
      }
    }
});
