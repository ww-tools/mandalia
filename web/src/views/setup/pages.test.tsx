// enforces: U4 (every error says what happened, what it means, and has a button), A21, A26,
// and the accessibility rules of spec 10 section 1: labels on fields, a visible focus target, one heading per page,
// the committing button never disabled.
import { screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { PAGES } from './model.ts';
import { renderSetup } from './test-harness.tsx';

const h1 = (name: string | RegExp): Promise<HTMLElement> => screen.findByRole('heading', { level: 1, name });
const ALL = ['folders', 'preflight', 'dependencies', 'instance', 'runtime', 'forge', 'runners', 'look', 'project'] as const;

describe('every page', () => {
  for (const page of PAGES) {
    it(`${page.id}: has one heading that takes focus, labelled fields, named buttons, and a committing button that is not disabled`, async () => {
      renderSetup({ at: `/setup/${page.id}`, done: page.id === 'finish' ? ALL : ALL.slice(0, Math.max(0, (ALL as readonly string[]).indexOf(page.steps[0] ?? 'folders'))) });
      const heading = await screen.findByRole('heading', { level: 1 });
      expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1);
      await waitFor(() => {
        expect(heading).toHaveFocus();
      });
      for (const control of Array.from(document.querySelectorAll('input, select, textarea'))) {
        const el = control as HTMLInputElement;
        expect(el.labels === null ? 0 : el.labels.length, `${el.outerHTML.slice(0, 80)} has a label`).toBeGreaterThan(0);
      }
      for (const button of screen.getAllByRole('button')) {
        expect(button).toHaveAccessibleName();
        expect(button).not.toBeDisabled();
      }
      // exactly one station is current, and it is the page's own
      const current = document.querySelectorAll('[aria-current="step"]');
      expect(current).toHaveLength(1);
      expect(current[0]?.textContent).toContain(page.station === 'place' ? 'Place' : page.station === 'check' ? 'Check' : page.station === 'install' ? 'Install' : page.station === 'connect' ? 'Connect' : 'Start');
    });
  }

  it('shows all five stations in order, with a caption each', async () => {
    renderSetup({ at: '/setup/welcome' });
    await h1('Welcome to mandalia');
    const list = screen.getByRole('list', { name: 'The five parts of setup' });
    const items = Array.from(list.querySelectorAll('li')).map((li) => li.textContent);
    expect(items).toEqual([
      '1. Placeyour look, and where things go',
      '2. Checkwhat this computer has',
      '3. Installthe only part that changes anything',
      '4. Connectan AI provider and a code host',
      '5. Startyour first project',
    ]);
  });

  it('has the committing button last and "Back" first in the bottom row, in reading order', async () => {
    renderSetup({ at: '/setup/folders' });
    await h1('Where should things go?');
    const names = screen.getAllByRole('button').map((b) => b.textContent);
    const back = names.indexOf('Back');
    const keep = names.indexOf('Keep every suggestion and go to Install');
    const check = names.indexOf('Check these folders');
    expect(back).toBeGreaterThan(-1);
    expect(back).toBeLessThan(keep);
    expect(keep).toBeLessThan(check);
  });
});

describe('errors', () => {

  it('shows the server\'s reason when an answer is not accepted, and keeps the page', async () => {
    const { user } = renderSetup({ at: '/setup/instance', done: ['folders', 'preflight', 'dependencies'] });
    await h1('Name and port');
    const port = screen.getByLabelText('Name');
    await user.clear(port);
    await user.type(port, 'Not A Name');
    await user.click(screen.getByRole('button', { name: 'Install mandalia' }));
    expect(await screen.findByText('That answer needs a change.')).toBeInTheDocument();
    expect(screen.getByText(/instance name: use 1 to 32 lower-case letters/)).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Name and port' })).toBeInTheDocument();
    // nothing was installed, so the record on the right is still empty
    expect(screen.getByText('Nothing on this computer has been changed yet.')).toBeInTheDocument();
  });

  it('says "Setup could not do that" with a button when a step fails inside setup', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    wizard.failNext('/api/run', 500, 'The disk is full.');
    await user.click(screen.getByRole('button', { name: 'Save and continue' }));
    expect(await screen.findByText('Setup could not do that.')).toBeInTheDocument();
    expect(screen.getByText('The disk is full.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
  });

  it('says that another step is still running when the server is busy', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    wizard.failNext('/api/run', 409, 'Another step is still running.');
    await user.click(screen.getByRole('button', { name: 'Save and continue' }));
    expect(await screen.findByText('Another step is still running.')).toBeInTheDocument();
    expect(screen.getByText('Wait for it to finish, then try again.')).toBeInTheDocument();
  });

  it('says so when the setup program is too old to know a request', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    wizard.failNext('/api/run', 404, 'There is no such address.');
    await user.click(screen.getByRole('button', { name: 'Save and continue' }));
    expect(await screen.findByText('This version of setup does not know that request. Start setup again.')).toBeInTheDocument();
  });
});

describe('Options and the first project', () => {
  it('names the project button by what it does', async () => {
    const { user } = renderSetup({ at: '/setup/project', done: ['folders', 'preflight', 'dependencies', 'instance', 'runtime', 'forge', 'runners', 'look'] });
    await h1('Your first project');
    expect(screen.getByRole('button', { name: 'Continue without a project' })).toBeInTheDocument();
    await user.type(screen.getByLabelText('Where the project lives'), 'https://example.com/me/site');
    expect(screen.getByRole('button', { name: 'Add this project' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Add this project' }));
    await h1('Finish');
  });

  it('saves the options and goes on', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/options', done: ['folders', 'preflight', 'dependencies', 'instance', 'runtime', 'forge'] });
    await h1('Options');
    const capacity = screen.getByLabelText('How much work at once');
    await user.clear(capacity);
    await user.type(capacity, '12');
    await user.click(screen.getByRole('button', { name: 'Save and continue' }));
    await h1('Your first project');
    expect(wizard.snapshot().state.answers.runner.capacity).toBe(12);
  });
});
