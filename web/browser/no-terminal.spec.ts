// The no-terminal run (spec 11-app section 7): from a fresh install, Simple views only, every step done through the
// screens. The only thing played by hand is the worker (`/__play`), because the mock kernel has none; the person's own
// steps never touch the API. Runs in WebKit and Chromium.
import { expect } from '@playwright/test';
import { fresh, settle, test } from './kit.ts';

test('a person with no terminal goes from nothing to a published change and back', async ({ page }) => {
  await fresh(page, 'empty');
  await page.goto('/');
  await settle(page);

  // Open the app: nothing on it says what to do first, with one button.
  await expect(page.getByText('You have no project yet.')).toBeVisible();
  await page.getByRole('button', { name: 'Add a project' }).click();

  // Add the example project: an empty website.
  await page.getByRole('button', { name: 'Start an empty project' }).click();
  await page.getByRole('button', { name: 'A website' }).click();
  await page.getByLabel('Name of the project').fill('example-site');
  await page.getByRole('button', { name: 'Start this project' }).click();
  await expect(page.getByText('How this project will be checked')).toBeVisible();
  await page.getByRole('button', { name: 'Use this' }).click();
  await expect(page.getByText('The project is added.')).toBeVisible();
  await page.getByRole('button', { name: 'mandalia' }).click();

  // Type a request in plain words. Three words are too few: the Planner asks one question, answered with buttons.
  await page.getByLabel('What should be made next?').fill('make it better');
  await page.getByRole('button', { name: 'Add request' }).click();
  await expect(page.getByText('What should be better about it?')).toBeVisible();
  await page.getByRole('button', { name: 'How it looks' }).click();
  await expect(page.getByRole('heading', { name: 'Here is the request' })).toBeVisible();

  // Press Start.
  await page.getByRole('button', { name: 'Start', exact: true }).click();
  await expect(page.getByText(/Added to the board/)).toBeVisible();
  const board = page.getByRole('list', { name: 'Asked' });
  await expect(board.getByRole('button').first()).toBeVisible();

  // A worker builds it and checks it (played by hand); the person sees it wait for their yes, and approves it.
  expect((await page.request.get('/__play')).ok()).toBe(true);
  await page.getByRole('button', { name: 'Approve' }).click();

  // See it published, then Undo this change from its own page.
  await expect(page.getByRole('list', { name: 'Done today' }).getByRole('button').first()).toBeVisible();
  await page.getByRole('list', { name: 'Done today' }).getByRole('button').first().click();
  await page.getByRole('button', { name: 'Show the change' }).click();
  await expect(page.getByText(/published/i).first()).toBeVisible();
  await page.getByRole('button', { name: 'Undo this change' }).click();
  // Undo files a new request that puts things back, and opens it.
  await expect(page.getByRole('heading', { level: 1, name: /^Undo: / })).toBeVisible();

  // Add and remove a credential.
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('link', { name: 'AI provider' }).or(page.getByRole('button', { name: 'AI provider' })).first().click();
  await expect(page.getByText('Stored. The value is never shown again.')).toBeVisible();
  await page.getByRole('button', { name: 'Replace' }).click();
  const secret = page.getByPlaceholder('Paste it here');
  await expect(secret).toHaveAttribute('type', 'password');
  await secret.fill('browser-test-value');
  await page.getByRole('button', { name: 'Store it' }).click();
  await expect(page.getByText('Stored. The value is never shown again.')).toBeVisible();
  expect(await page.content()).not.toContain('browser-test-value');
  await page.getByRole('button', { name: 'Remove', exact: true }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Remove it' }).click();
  await expect(page.getByText('Removed.')).toBeVisible();

  // Change a setting and see it kept.
  await page.getByRole('button', { name: 'Settings' }).click();
  await page.getByRole('link', { name: 'Look' }).or(page.getByRole('button', { name: 'Look' })).first().click();
  const quiet = page.getByLabel('Quiet from');
  await quiet.fill('22:30');
  await quiet.blur();
  await page.reload();
  await settle(page);
  await expect(page.getByLabel('Quiet from')).toHaveValue('22:30');

  // Pause and resume.
  await page.getByRole('button', { name: 'Pause all work' }).click();
  const bar = page.getByRole('banner');
  await expect(bar.getByRole('button', { name: 'Resume' })).toBeVisible();
  await bar.getByRole('button', { name: 'Resume' }).click();
  await expect(bar.getByRole('button', { name: 'Pause all work' })).toBeVisible();
});
