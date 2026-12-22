// An automated accessibility check (axe, WCAG 2.1 A and AA) of every main view, in every built-in colour set, by day
// and by lamplight, in both engines (spec 11-app section 6, spec 14 section 2 "Accessibility").
import AxeBuilder from '@axe-core/playwright';
import { expect } from '@playwright/test';
import { COLOUR_SETS, fresh, mainRoutes, open, test } from './kit.ts';

// A change of look fades some backgrounds while the words change at once: a contrast check made in between would see
// colours no look has. With less motion asked for, nothing fades.
test.use({ contextOptions: { reducedMotion: 'reduce' } });

const TAGS = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'];

for (const colours of COLOUR_SETS) {
  for (const light of ['day', 'lamplight'] as const) {
    test(`axe: every main view in ${colours} by ${light}`, async ({ page }) => {
      test.setTimeout(240_000);
      await fresh(page, 'default', { colours, light });
      const routes = await mainRoutes(page);
      const found: string[] = [];
      for (const route of routes) {
        await open(page, route);
        await expect(page.locator('html')).toHaveAttribute('data-pack', `${colours}-${light === 'day' ? 'day' : 'lamplight'}`);
        await expect(page.locator('main .ui-error'), `${route} shows an error`).toHaveCount(0);
        expect((await page.locator('main').innerText()).length, `${route} is empty`).toBeGreaterThan(20);
        const result = await new AxeBuilder({ page }).withTags(TAGS).analyze();
        expect(result.passes.length, 'axe ran its rules').toBeGreaterThan(10);
        for (const v of result.violations) {
          found.push(`${route}: ${v.id} (${v.impact ?? '?'}) ${v.nodes.length} node(s), e.g. ${v.nodes[0]?.target.join(' ') ?? ''}: ${v.nodes[0]?.failureSummary?.split('\n')[1]?.trim() ?? ''}`);
        }
      }
      expect(found, 'accessibility violations').toEqual([]);
    });
  }
}

test('axe is really looking: it reports text with too little contrast and a button with no name', async ({ page }) => {
  await page.goto('/');
  await page.setContent('<main><p style="color:#bbb;background:#fff">faint words</p><button></button></main>');
  const result = await new AxeBuilder({ page }).withTags(TAGS).analyze();
  const ids = result.violations.map((v) => v.id);
  expect(ids).toContain('color-contrast');
  expect(ids).toContain('button-name');
});
