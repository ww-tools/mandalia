// Asking for work and setting up a project, in real browsers: change the proposed checks before saving them, ask for
// something, see the plan in plain words, and drop it. The new parts must pass the same layout checks as the rest.
import { expect } from '@playwright/test';
import { fresh, layoutProblems, nothingWrong, settle, test } from './kit.ts';

test('a person changes the proposed checks, asks for work, reads the plan and drops it', async ({ page }) => {
  await fresh(page, 'empty');
  await page.goto('/#/projects/add');
  await settle(page);
  await page.getByRole('button', { name: 'Start an empty project' }).click();
  await page.getByRole('button', { name: 'A website' }).click();
  await page.getByLabel('Name of the project').fill('example-site');
  await page.getByRole('button', { name: 'Start this project' }).click();
  await page.getByRole('button', { name: 'Change the checks' }).click();
  await page.getByText('Details').first().click();
  await page.getByLabel('How it runs').first().fill('npm run all');
  nothingWrong(await layoutProblems(page));
  await page.getByRole('button', { name: 'Save these checks' }).click();
  await expect(page.getByText('The project is added.')).toBeVisible();

  await page.getByRole('button', { name: 'mandalia' }).click();
  await page.getByLabel('What should be made next?').fill('Add a search box to the front page');
  await page.getByRole('button', { name: 'Add request' }).click();
  await expect(page.getByRole('heading', { name: 'Here is the request' })).toBeVisible();
  nothingWrong(await layoutProblems(page));
  await page.getByRole('button', { name: 'Cancel', exact: true }).click();
  await page.getByRole('button', { name: 'Cancel the draft' }).click();
  await expect(page.getByRole('heading', { name: 'Here is the request' })).toHaveCount(0);
});

test('the lines of a change are shown as text on the request page', async ({ page }) => {
  await fresh(page);
  await page.goto('/#/requests/SITE-26?change=1');
  await settle(page);
  await page.getByText('Show the lines of src/styles/header.css').click();
  await expect(page.getByLabel('Lines changed in src/styles/header.css')).toBeVisible();
  nothingWrong(await layoutProblems(page));
});

// A plan of several requests is longer than the window: nothing may be drawn over anything else, and Start must be
// there for the person to press.
for (const size of [{ width: 1280, height: 800 }, { width: 800, height: 600 }]) {
  test(`a long plan lies over nothing and can be started at ${size.width}`, async ({ page }) => {
    await page.setViewportSize(size);
    await fresh(page);
    await page.goto('/#/');
    await settle(page);
    await page.getByLabel('What should be made next?').fill(`Add ${'averylongword'.repeat(12)}, add a tag page, and then add a contact page`);
    await page.getByRole('button', { name: 'Add request' }).click();
    await expect(page.getByRole('heading', { name: /three requests/ })).toBeVisible();
    const found = await layoutProblems(page);
    // the box keeps one line of what was typed and scrolls within itself
    nothingWrong({ ...found, clipped: found.clipped.filter((c) => !c.startsWith('<input')) });
    const draft = await page.getByRole('region', { name: 'The draft' }).evaluate((el) => ({ hidden: el.scrollHeight - el.clientHeight, wide: el.scrollWidth - el.clientWidth }));
    expect(draft, 'part of the plan is cut off inside its own box').toEqual({ hidden: 0, wide: 0 });
    await page.getByRole('button', { name: 'Start', exact: true }).click();
    await expect(page.getByText(/Added three requests/)).toBeVisible();
    // the words of the request are repeated on the page, and must wrap there too
    expect((await layoutProblems(page)).overflowX, 'the page scrolls sideways').toBe(false);
  });
}
