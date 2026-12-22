// Helpers shared by the browser tests: a fresh mock kernel for each test, the person's look, and the checks that
// need a real layout engine (nothing clipped, nothing overlapping, no control under 44 px).
import { expect, test as base } from '@playwright/test';
import type { Page } from '@playwright/test';
import { PORT } from './ports.ts';

/** `test` with the address of this shard's own mock kernel. Every browser test uses it. */
export const test = base.extend({
  baseURL: async ({ browserName: _ }, give, info) => {
    await give(`http://localhost:${PORT + info.parallelIndex}`);
  },
});

type Look = {
  colours?: string;
  light?: 'system' | 'day' | 'lamplight';
  typefaces?: 'averia' | 'alegreya' | 'clear' | 'round' | 'system';
  text_size?: 'small' | 'regular' | 'large' | 'largest';
};

export const TYPEFACES = ['averia', 'alegreya', 'clear', 'round', 'system'] as const;
export const SIZES = ['small', 'regular', 'large', 'largest'] as const;
export const COLOUR_SETS = ['pink-and-cream', 'gold-and-rose', 'strawberries-and-cream', 'sage-and-cream', 'plum-and-blush', 'linen-and-ink'] as const;

/** The smallest window the interface supports (CONTRACT.md, "The smallest window"). */
export const SMALLEST = { width: 800, height: 600 };

let counter = 0;

/** Starts a fresh mock kernel in a scenario, then optionally sets the look through the kernel's own API. */
export async function fresh(page: Page, scenario = 'default', look: Look = {}): Promise<void> {
  const reset = await page.request.get(`/__reset?scenario=${scenario}`);
  expect(reset.ok()).toBe(true);
  if (Object.keys(look).length > 0) {
    counter += 1;
    const r = await page.request.patch('/api/v1/personal', {
      headers: { 'X-Window': '1', 'Idempotency-Key': `browser-${Date.now()}-${counter}`, 'Content-Type': 'application/json' },
      data: { look },
    });
    expect(r.ok()).toBe(true);
  }
  // The cached look would win until the kernel answers; start clean.
  await page.addInitScript(() => {
    try {
      window.localStorage.removeItem('mandalia.look');
    } catch {
      // nothing to clear
    }
  });
}

export async function settle(page: Page): Promise<void> {
  // The event stream never goes quiet, so wait for the page itself: a main area, nothing still loading, fonts ready.
  await page.locator('main').first().waitFor();
  await page.locator('.ui-loading').first().waitFor({ state: 'detached' }).catch(() => undefined);
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  await page.waitForTimeout(150);
}

export interface LayoutProblems {
  small: string[];
  clipped: string[];
  overlapping: string[];
  overflowX: boolean;
}

/**
 * Looks at the page the way a person would: every control at least 44 px tall (and wide enough to press), no text cut
 * off inside its box, no two controls drawn on top of each other, nothing pushing the page sideways.
 */
export async function layoutProblems(page: Page): Promise<LayoutProblems> {
  return page.evaluate(() => {
    const describe = (el: Element): string => {
      const labelled = el instanceof HTMLInputElement || el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement ? (el.labels?.[0]?.textContent ?? el.getAttribute('type') ?? '') : null;
      const text = (el.getAttribute('aria-label') ?? labelled ?? el.textContent).trim().replace(/\s+/g, ' ').slice(0, 40);
      return `<${el.tagName.toLowerCase()}${el.id === '' ? '' : `#${el.id}`}> "${text}"`;
    };
    const visible = (el: Element): DOMRect | null => {
      const r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) return null;
      // Inside a closed <details>, or otherwise not rendered.
      if (typeof el.checkVisibility === 'function' && !el.checkVisibility({ contentVisibilityAuto: true, visibilityProperty: true, opacityProperty: true })) return null;
      const s = getComputedStyle(el);
      if (s.visibility === 'hidden' || s.display === 'none' || Number(s.opacity) === 0) return null;
      // Skip links and the like that are meant to be off screen until focused.
      if (r.right < 0 || r.bottom < 0) return null;
      return r;
    };
    const controls = Array.from(document.querySelectorAll('button, a[href], input:not([type=hidden]), select, textarea, [role=button], [role=tab], summary')).filter((el) => {
      if (el.closest('.skip-link') !== null) return false;
      const r = visible(el);
      if (r === null) return false;
      // A checkbox or radio drawn inside a larger label is pressed through the label.
      if (el instanceof HTMLInputElement && (el.type === 'checkbox' || el.type === 'radio') && el.closest('label') !== null) return false;
      // A link inside running text is not a control in its own right.
      if (el instanceof HTMLAnchorElement && getComputedStyle(el).display === 'inline') return false;
      return true;
    });
    const small = controls.filter((el) => (visible(el)?.height ?? 99) < 43.5).map((el) => `${describe(el)} is ${Math.round(visible(el)?.height ?? 0)} px tall`);
    const clipped: string[] = [];
    for (const el of Array.from(document.querySelectorAll('body *'))) {
      const s = getComputedStyle(el);
      if (visible(el) === null) continue;
      const cuts = s.overflowX === 'hidden' || s.overflowX === 'clip' || s.textOverflow === 'ellipsis';
      if (cuts && el.scrollWidth > el.clientWidth + 1 && el.clientWidth > 2) clipped.push(`${describe(el)} (text ${el.scrollWidth} px in ${el.clientWidth} px)`);
      const cutsY = s.overflowY === 'hidden' || s.overflowY === 'clip';
      if (cutsY && el.scrollHeight > el.clientHeight + 1 && el.clientHeight > 2 && el.children.length === 0) clipped.push(`${describe(el)} (text ${el.scrollHeight} px high in ${el.clientHeight} px)`);
    }
    const overlapping: string[] = [];
    for (let i = 0; i < controls.length; i += 1) {
      for (let j = i + 1; j < controls.length; j += 1) {
        const a = controls[i];
        const b = controls[j];
        if (a === undefined || b === undefined || a.contains(b) || b.contains(a)) continue;
        const ra = visible(a);
        const rb = visible(b);
        if (ra === null || rb === null) continue;
        const w = Math.min(ra.right, rb.right) - Math.max(ra.left, rb.left);
        const h = Math.min(ra.bottom, rb.bottom) - Math.max(ra.top, rb.top);
        if (w > 2 && h > 2) overlapping.push(`${describe(a)} over ${describe(b)}`);
      }
    }
    const overflowX = document.documentElement.scrollWidth > window.innerWidth + 1;
    return { small, clipped, overlapping, overflowX };
  });
}

export function nothingWrong(p: LayoutProblems): void {
  expect(p.small, 'controls under 44 px tall').toEqual([]);
  expect(p.clipped, 'text cut off inside its box').toEqual([]);
  expect(p.overlapping, 'controls drawn over each other').toEqual([]);
  expect(p.overflowX, 'the page scrolls sideways').toBe(false);
}

/** The views a person can reach, as routes. `{run}` is filled in with a real run id by `mainRoutes`. */
const SETTINGS_SECTIONS = ['general', 'folders', 'ai_provider', 'agents', 'code_host', 'spending', 'automation', 'workers', 'look', 'modules', 'backups', 'history', 'advanced', 'about'] as const;

export async function mainRoutes(page: Page): Promise<string[]> {
  const runs = (await (await page.request.get('/api/v1/runs?limit=5')).json()) as { items: { id: string }[] };
  const run = runs.items[0]?.id ?? 'RUN-1';
  return [
    '/',
    '/needs-you',
    '/requests/SITE-26',
    '/projects',
    '/projects/my-site',
    '/projects/add',
    ...SETTINGS_SECTIONS.map((s) => `/settings/${s}`),
    '/advanced',
    '/advanced/tickets',
    '/advanced/tickets/SITE-26',
    '/advanced/runs',
    `/advanced/runs/${run}`,
    '/advanced/services',
    '/advanced/schedules',
    '/advanced/budget',
    '/advanced/system',
  ];
}

export async function open(page: Page, route: string): Promise<void> {
  await page.goto(`/#${route}`);
  await settle(page);
}
