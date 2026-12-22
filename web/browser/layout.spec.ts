// Every main view at each of the four word sizes and each of the five typeface pairs, at the smallest supported window
// (CONTRACT.md, "The smallest window": 800 by 600): nothing clipped, nothing overlapping, no control under 44 px, and
// the page never scrolls sideways. These need a real layout engine, so they cannot run in the unit tests.
import { expect, test } from '@playwright/test';
import { fresh, layoutProblems, mainRoutes, open, SIZES, SMALLEST, TYPEFACES } from './kit.ts';
import type { LayoutProblems } from './kit.ts';

test.use({ viewport: SMALLEST });

const PAGES = ['welcome', 'look', 'folders', 'preflight', 'dependencies', 'instance', 'runtime', 'forge', 'options', 'project', 'finish'];

function report(route: string, p: LayoutProblems): string[] {
  const out: string[] = [];
  for (const s of p.small) out.push(`${route}: under 44 px: ${s}`);
  for (const s of p.clipped) out.push(`${route}: clipped: ${s}`);
  for (const s of p.overlapping) out.push(`${route}: overlap: ${s}`);
  if (p.overflowX) out.push(`${route}: the page scrolls sideways`);
  return out;
}

for (const typefaces of TYPEFACES) {
  for (const text_size of SIZES) {
    test(`layout: ${typefaces}, ${text_size} words, ${SMALLEST.width} by ${SMALLEST.height}`, async ({ page }) => {
      test.setTimeout(240_000);
      const found: string[] = [];
      await fresh(page, 'default', { typefaces, text_size, light: 'day' });
      const routes = await mainRoutes(page);
      for (const route of routes) {
        await open(page, route);
        await expect(page.locator('html')).toHaveAttribute('data-type', typefaces);
        found.push(...report(route, await layoutProblems(page)));
      }
      // A busy board, where "n more" has to fit.
      await fresh(page, 'busy', { typefaces, text_size, light: 'day' });
      await open(page, '/');
      found.push(...report('/ (busy)', await layoutProblems(page)));
      // The setup pages.
      await fresh(page, 'firstRun', { typefaces, text_size, light: 'day' });
      for (const id of PAGES) {
        await open(page, `/setup/${id}`);
        found.push(...report(`/setup/${id}`, await layoutProblems(page)));
      }
      expect(found, 'layout problems').toEqual([]);
    });
  }
}
