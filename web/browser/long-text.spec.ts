// What an agent writes can hold one very long word (a path, an address, a hash). Every page must wrap it rather than
// push the page sideways or lose its end off the edge.
import { expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import { fresh, layoutProblems, open, SMALLEST, test } from './kit.ts';

const LONG = 'averylongword'.repeat(14);

/** Puts the long word at the end of every sentence the kernel sends. Gives back how many answers are still on their way. */
async function longSentences(page: Page): Promise<() => number> {
  let waiting = 0;
  const lengthen = (v: unknown): unknown => {
    if (typeof v === 'string') return /^[A-Z].* .*[.?]$/.test(v) ? `${v} ${LONG}` : v;
    if (Array.isArray(v)) return v.map(lengthen);
    if (v !== null && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, lengthen(x)]));
    return v;
  };
  await page.route(
    // The kernel's addresses and the setup program's.
    (url) => url.pathname.startsWith('/api/') && url.pathname !== '/api/v1/stream',
    async (route) => {
      waiting += 1;
      const response = await route.fetch();
      if (!(response.headers()['content-type'] ?? '').includes('json')) await route.fulfill({ response });
      else await route.fulfill({ response, json: lengthen(await response.json()) });
      waiting -= 1;
    },
  );
  return () => waiting;
}

// The pages that show a whole sentence from the kernel today. The others get no long word, so there the look below finds
// nothing to check.
const WITH_SENTENCES = ['/', '/needs-you', '/requests/SITE-26?change=1', '/settings/ai_provider', '/settings/history', '/advanced/system'];

/** The elements that reach past the right edge of the window, or of the box that hides or scrolls them. */
async function pastTheEdge(page: Page): Promise<string[]> {
  return page.evaluate((word) => {
    const found: string[] = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) {
      const el = node.parentElement;
      if (el === null || !(node.textContent ?? '').includes(word) || !el.checkVisibility() || el.closest('pre, select, option, [class*=visually-hidden]') !== null) continue;
      const range = document.createRange();
      range.selectNodeContents(node);
      const right = Math.max(...Array.from(range.getClientRects(), (r) => r.right));
      let edge = window.innerWidth;
      for (let box: Element | null = el; box !== null; box = box.parentElement) {
        if (getComputedStyle(box).overflowX !== 'visible') edge = Math.min(edge, box.getBoundingClientRect().right);
      }
      if (right > edge + 1) found.push(`<${el.tagName.toLowerCase()} class="${el.className}"> ends ${Math.round(right - edge)} px past the edge`);
    }
    return [...new Set(found)];
  }, LONG);
}

for (const route of ['/', '/needs-you', '/requests/SITE-26?change=1', '/projects', '/projects/my-site', '/settings/ai_provider', '/settings/history', '/advanced', '/advanced/services', '/advanced/system']) {
  test(`long words from the kernel stay on ${route}`, async ({ page }) => {
    await page.setViewportSize(SMALLEST);
    await fresh(page);
    const waiting = await longSentences(page);
    await open(page, route);
    // Without the long word on the page there would be nothing to check.
    if (WITH_SENTENCES.includes(route)) await expect(page.locator('body')).toContainText(LONG);
    // On a busy computer an answer can be later than any fixed wait: look only when none is on its way.
    await expect.poll(waiting).toBe(0);
    await page.waitForTimeout(500);
    expect(await pastTheEdge(page)).toEqual([]);
  });
}

test('long words from the setup program stay on every setup page', async ({ page }) => {
  test.setTimeout(120_000);
  await page.setViewportSize(SMALLEST);
  await fresh(page, 'firstRun');
  await longSentences(page);
  await page.goto('/');
  const on = async (name: string): Promise<void> => {
    await expect(page.getByRole('heading', { level: 1, name })).toBeVisible({ timeout: 30_000 });
    await page.waitForTimeout(300);
    expect(await pastTheEdge(page), name).toEqual([]);
  };
  const press = async (name: string | RegExp): Promise<void> => {
    await page.getByRole('button', { name }).first().click({ timeout: 30_000 });
  };
  await on('Welcome to mandalia');
  await press('Next: make it yours');
  await on('Make it yours');
  await press('Next: where things go');
  await on('Where should things go?');
  await press('Check these folders');
  await on('Check this computer');
  await press('Next: what mandalia needs');
  await on('What mandalia needs');
  await press('Next: name and port');
  await on('Name and port');
  await press('Install mandalia');
  await press('Next: AI provider');
  await on('AI provider');
  await press(/^API key/);
  await on('AI provider');
  await press('Skip for now');
  await on('Code host');
  await press(/token/i);
  await on('Code host');
  await press('Skip for now');
  await on('Options');
  await press('Save and continue');
  await on('Your first project');
  await press('Skip for now');
  await on('Finish');
});

test('long words stay inside the dialog that connects a code host', async ({ page }) => {
  await page.setViewportSize(SMALLEST);
  await fresh(page);
  await longSentences(page);
  await open(page, '/settings/code_host');
  await page.getByRole('button', { name: 'Connect a code host' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('button', { name: 'GitHub' })).toBeVisible();
  expect(await pastTheEdge(page)).toEqual([]);
  await dialog.getByRole('button', { name: 'GitHub' }).click();
  await expect(dialog.getByLabel('Token')).toBeVisible();
  expect(await pastTheEdge(page)).toEqual([]);
});

test('a long word in a run log is wrapped inside it', async ({ page }) => {
  await page.setViewportSize(SMALLEST);
  await fresh(page);
  await page.route(
    (url) => /^\/api\/v1\/.*\/log/.test(url.pathname),
    async (route) => {
      const response = await route.fetch();
      const chunk = (await response.json()) as { text: string };
      await route.fulfill({ response, json: { ...chunk, text: `${chunk.text}\n${LONG}${LONG}\n` } });
    },
  );
  await open(page, '/advanced/tickets/SHOP-12');
  await page.getByRole('button', { name: /^Show the log of attempt/ }).first().click();
  const log = page.getByRole('log').first();
  await expect(log).toContainText(LONG);
  expect(await log.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
  expect((await layoutProblems(page)).overflowX).toBe(false);
});
