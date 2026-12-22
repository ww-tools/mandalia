// A person's way through the interface as the real kernel serves it: sign in by the single-use address, ask for
// something, start the plan, see it published, and change one setting. Nothing here is mocked.
import { connect, createServer } from 'node:net';
import type { Server } from 'node:net';
import { expect, test } from '@playwright/test';

function told(name: string): string {
  const value = process.env[name];
  if (value === undefined || value === '') throw new Error(`the stage named no ${name}`);
  return value;
}

// The kernel takes changes only from a page on this computer, so the page is reached on localhost, as a person's is.
let relay: Server;
test.beforeAll(async () => {
  const [host = '', port = ''] = told('KERNEL').split(':');
  relay = createServer((near) => {
    const far = connect(Number(port), host);
    near.pipe(far).pipe(near);
    near.on('error', () => far.destroy());
    far.on('error', () => near.destroy());
  });
  await new Promise<void>((done) => relay.listen(7700, done));
});
test.afterAll(() => {
  relay.close();
});

test('asking for work, seeing it merged, and changing a setting', async ({ page }) => {
  const problems: string[] = [];
  page.on('pageerror', (e) => problems.push(e.message));
  page.on('response', (r) => {
    const path = new URL(r.url()).pathname;
    // Modules are not in the kernel yet; the page then shows none. Remove this line with their routes.
    if (r.status() === 404 && path === '/api/v1/modules') return;
    if (r.status() >= 400) problems.push(`${r.status()} ${r.request().method()} ${path}`);
  });
  await page.goto(told('ENTER'));

  await page.getByLabel('What should be made next?').fill('Add a note that says hello');
  await page.getByRole('button', { name: 'Add request' }).click();
  await expect(page.getByRole('heading', { name: 'Here is the request' })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'Add a greeting note' })).toBeVisible();
  await page.getByRole('button', { name: 'Start', exact: true }).click();
  await expect(page.getByText('Added to the board: Add a greeting note.')).toBeVisible();

  // The page follows the work by itself.
  await page.goto('/#/requests/HI-1');
  const stages = page.getByRole('list', { name: 'Stages of this request' });
  await expect(stages.getByRole('listitem').filter({ hasText: 'Published' })).toContainText('Done');

  await page.goto('/#/settings/spending');
  const kept = page.getByLabel('Allowance kept for you');
  await kept.fill('35');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  // This one can cost the person, so the page asks first.
  await page.getByRole('button', { name: 'Save it anyway' }).click();
  await expect(page.getByText('Saved.')).toBeVisible();
  await page.reload();
  await expect(kept).toHaveValue('35');

  expect(problems).toEqual([]);
});
