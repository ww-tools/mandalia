// The AI connection in Settings, by keyboard, in real engines: the vendor's program, its sign-in and the code.
import AxeBuilder from '@axe-core/playwright';
import { expect } from '@playwright/test';
import { fresh, layoutProblems, nothingWrong, open, SMALLEST, test } from './kit.ts';

// A change of look fades some backgrounds while the words change at once: a contrast check made in between would see
// colours no look has. With less motion asked for, nothing fades.
test.use({ contextOptions: { reducedMotion: 'reduce' } });

test('a subscription is connected: agree, install, sign in, paste the code', async ({ page }) => {
  await page.setViewportSize(SMALLEST);
  await fresh(page, 'firstRun');
  await open(page, '/settings/ai_provider');
  await page.getByRole('button', { name: 'Add an AI provider' }).press('Enter');
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: "The provider's subscription" }).press('Enter');
  await dialog.getByLabel('I have read the terms and I agree.').press('Space');
  await dialog.getByRole('button', { name: 'Install it' }).press('Enter');
  await dialog.getByRole('button', { name: 'Start signing in' }).press('Enter');
  await expect(dialog.getByRole('link', { name: 'Open the sign-in page' })).toBeVisible();
  // The dialog is drawn over the page on purpose, so the page behind its veil is left out of the look.
  const veil = await page.addStyleTag({ content: 'body * { visibility: hidden } .ui-dialog__veil, .ui-dialog__veil * { visibility: visible }' });
  nothingWrong(await layoutProblems(page));
  await veil.evaluate((style) => {
    (style as Element).remove();
  });
  const axe = await new AxeBuilder({ page }).include('.ui-dialog').withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']).analyze();
  expect(axe.violations.map((v) => v.id)).toEqual([]);
  const code = dialog.getByLabel('Code from the sign-in page');
  await code.fill('a-code');
  await code.press('Enter');
  await expect(code).toHaveCount(0);
  await expect(dialog.getByText('You are signed in.')).toBeVisible();
  await dialog.getByRole('button', { name: 'Close' }).press('Enter');
  await expect(page.getByText('Not checked: a subscription cannot list its models.')).toBeVisible();
});
