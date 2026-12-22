// The setup pages from Welcome to Finish (spec 10 section 1 and 3.7, spec 11-app section 7), against the mock of the
// setup server that `serve-mock.mjs` serves. A first visit is sent to setup by the interface itself.
import { expect } from '@playwright/test';
import type { Page } from '@playwright/test';
import { fresh, test } from './kit.ts';

const heading = (page: Page, name: string) => page.getByRole('heading', { level: 1, name });

test('a first visit walks every setup page with the suggestions and ends on a finished page', async ({ page }) => {
  test.setTimeout(90_000);
  await fresh(page, 'firstRun');
  await page.goto('/');
  await expect(heading(page, 'Welcome to mandalia')).toBeVisible();
  // Setup has no top bar and no status line: it is its own window.
  await expect(page.getByRole('banner')).toHaveCount(0);
  await expect(page.getByText('Nothing on this computer has been changed yet.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Back' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Next: make it yours' }).click();

  await expect(heading(page, 'Make it yours')).toBeVisible();
  // The look applies at once, with no restart: choose lamplight and the page changes.
  await page.getByRole('button', { name: 'By lamplight' }).click();
  await expect(page.locator('html')).toHaveAttribute('data-mode', 'eve');
  await page.getByRole('button', { name: 'By day' }).click();
  await expect(page.locator('html')).toHaveAttribute('data-mode', 'day');
  await page.getByRole('button', { name: 'Next: where things go' }).click();

  await expect(heading(page, 'Where should things go?')).toBeVisible();
  await page.getByRole('button', { name: 'Check these folders' }).click();

  await expect(heading(page, 'Check this computer')).toBeVisible();
  await page.getByRole('button', { name: 'Next: what mandalia needs' }).click();

  await expect(heading(page, 'What mandalia needs')).toBeVisible();
  await page.getByRole('button', { name: 'Next: name and port' }).click({ timeout: 20_000 });

  await expect(heading(page, 'Name and port')).toBeVisible();
  await page.getByRole('button', { name: 'Install mandalia' }).click();
  await page.getByRole('button', { name: 'Next: AI provider' }).click({ timeout: 20_000 });
  await expect(page.getByRole('complementary', { name: 'Setup notes' })).toContainText(/Added mandalia to the PATH/);

  await expect(heading(page, 'AI provider')).toBeVisible();
  await page.getByRole('button', { name: 'Skip for now' }).click();
  await expect(heading(page, 'Code host')).toBeVisible();
  await page.getByRole('button', { name: 'Skip for now' }).click();
  await expect(heading(page, 'Options')).toBeVisible();
  await page.getByRole('button', { name: 'Save and continue' }).click();
  await expect(heading(page, 'Your first project')).toBeVisible();
  await page.getByRole('button', { name: 'Skip for now' }).click();
  await expect(heading(page, 'Finish')).toBeVisible();
  await page.getByRole('button', { name: 'Open mandalia' }).click({ timeout: 30_000 });
  await expect(heading(page, 'Setup is finished')).toBeVisible();
});
