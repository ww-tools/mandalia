// Nothing is lost by a click, and "Try again" does the action again (U4, U6), in real browsers.
import { expect } from '@playwright/test';
import { fresh, layoutProblems, nothingWrong, settle, test } from './kit.ts';

test('U4 "Try again" after a failed answer sends the same answer, once', async ({ page }) => {
  await fresh(page);
  const sent: string[] = [];
  await page.route('**/api/v1/questions/*/answer', async (route) => {
    sent.push(route.request().postData() ?? '');
    if (sent.length === 1) await route.fulfill({ status: 500, contentType: 'application/json', body: '{"code":"server_error","message":"no"}' });
    else await route.continue();
  });
  await page.goto('/#/needs-you');
  await settle(page);
  const question = page.getByRole('group', { name: 'Which currency should prices be shown in?' });
  await question.getByRole('button', { name: 'Euros' }).click();
  const retry = page.getByRole('alert').getByRole('button', { name: 'Try again' });
  nothingWrong(await layoutProblems(page));
  await retry.dblclick();
  await expect(question).toHaveCount(0);
  expect(sent).toHaveLength(2);
  expect(sent[1]).toBe(sent[0]);
});

test('U6 cancelling a draft asks once, and the typed words come back to the box', async ({ page }) => {
  const words = 'Add a dark mode switch to the settings page';
  await fresh(page);
  await page.goto('/#/');
  await settle(page);
  const box = page.getByLabel('What should be made next?');
  await box.fill(words);
  await page.getByRole('button', { name: 'Add request' }).click();
  await page.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Keep the draft' })).toBeFocused();
  // The dialog is meant to lie over the page behind it; its own two buttons must not lie over each other.
  const found = await layoutProblems(page);
  nothingWrong({ ...found, overlapping: found.overlapping.filter((pair) => pair.split('the draft"').length === 3) });
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: 'Here is the request' })).toBeVisible();
  await page.getByRole('button', { name: 'Cancel', exact: true }).click();
  await page.getByRole('button', { name: 'Cancel the draft' }).click();
  await expect(page.getByRole('heading', { name: 'Here is the request' })).toHaveCount(0);
  await expect(box).toHaveValue(words);
  await expect(box).toBeFocused();
});
