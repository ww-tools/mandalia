import { expect, type Locator, type Page } from "@playwright/test";

// What the tests of the way back to the top share: where it is, and what it lies over.

export const box = async (at: Locator) => (await at.boundingBox()) ?? { x: 0, y: -1, width: 0, height: 0 };
/** Whether nothing lies over the middle of it. */
export const onTop = (at: Locator) =>
  at.evaluate((e) => {
    const r = e.getBoundingClientRect();
    const found = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
    return found !== null && (e.contains(found) || found.contains(e));
  });
/** About `count` places between `from` and `to`, both among them. */
export const steps = (from: number, to: number, count: number): number[] =>
  Array.from({ length: count }, (_, i) => Math.round(from + ((to - from) * i) / (count - 1)));

/**
 * What can be pressed or dragged and is shown where the button is, by its words. What a box cuts off is not there. A row
 * that is a link as a whole (`.row-link`) counts only where its words are: such rows fill the width and leave no place.
 */
export const under = (button: Locator) =>
  button.evaluate((self) => {
    const r = self.getBoundingClientRect();
    const pressed =
      'a[href], button, input, select, textarea, summary, label, [role="button"], [role="tab"], [draggable="true"], [data-key], .status-line, .toast';
    const found = new Set<Element>();
    for (const x of [r.left + 1, r.left + r.width / 2, r.right - 1])
      for (const y of [r.top + 1, r.top + r.height / 2, r.bottom - 1])
        for (const e of document.elementsFromPoint(x, y)) if (e !== self && !e.contains(self) && !self.contains(e) && e.matches(pressed)) found.add(e);
    for (const e of [...found].filter((link) => link.matches(".row-link a"))) {
      const words = e.getBoundingClientRect();
      if (words.right <= r.left || words.left >= r.right || words.bottom <= r.top || words.top >= r.bottom) found.delete(e);
    }
    return [...found].map((e) => `${e.tagName} ${(e.textContent ?? "").trim().slice(0, 40)}`);
  });

/** The page's button at one place of the way down: in sight and on top, and over nothing that can be pressed. */
export async function there(page: Page, button: Locator, y: number, where: string): Promise<{ x: number; y: number }> {
  await page.evaluate((top) => scrollTo({ top, behavior: "instant" }), y);
  await expect(button, where).toBeVisible();
  await expect(button, where).toBeInViewport({ ratio: 1 });
  await expect.poll(() => under(button), { message: where }).toEqual([]);
  expect(await onTop(button), where).toBe(true);
  return box(button);
}

export const rest = (page: Page) => page.evaluate(() => document.documentElement.scrollHeight - innerHeight);

/** Opens every folded row of the timeline, also those that opening shows, so that the page is as long as it gets. */
export async function openFolds(page: Page): Promise<void> {
  const folded = page.locator('.tl-chart .tl-fold[aria-expanded="false"]');
  await expect(page.locator(".tl-chart .tl-fold").first()).toBeVisible();
  while ((await folded.count()) > 0) await folded.first().click();
}
