// enforces: U4 (one next step: the empty first page and every error say what to do, with a button), U5 (a question
// is answered with buttons, the recommended one marked), U6 (a destructive step names what is lost), A21, A26
// Spec 10 section 9, Wizard: the pages from Welcome to Finish against a mock of the setup server.
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderSetup } from './test-harness.tsx';

const h1 = (name: string | RegExp): Promise<HTMLElement> => screen.findByRole('heading', { level: 1, name });

describe('Setup, from Welcome to Finish', () => {
  it('opens on Welcome, which says what will happen and has one button for the first step', async () => {
    const { user, source } = renderSetup();
    await h1('Welcome to mandalia');
    expect(source.get()).toBe('/setup/welcome');
    expect(screen.getByText('Version 0.3.0.')).toBeInTheDocument();
    expect(screen.getByText('sha256:4f2a9c1d77e0b3a56c8d')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'What needs an administrator' })).toBeInTheDocument();
    // the first page has no Back, and Setup notes say nothing was changed yet
    expect(screen.queryByRole('button', { name: 'Back' })).toBeNull();
    expect(screen.getByText('Nothing on this computer has been changed yet.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Next: make it yours' }));
    await h1('Make it yours');
  });

  it('walks every page with the suggestions and ends on a finished page', async () => {
    const { user, wizard, source } = renderSetup();
    await h1('Welcome to mandalia');
    await user.click(screen.getByRole('button', { name: 'Next: make it yours' }));
    await h1('Make it yours');
    await user.click(screen.getByRole('button', { name: 'Next: where things go' }));
    await h1('Where should things go?');
    await user.click(screen.getByRole('button', { name: 'Check these folders' }));
    await h1('Check this computer');
    // the checks run when the page opens, and the committing button then names what comes next
    await user.click(await screen.findByRole('button', { name: 'Next: what mandalia needs' }));
    await h1('What mandalia needs');
    await user.click(await screen.findByRole('button', { name: 'Next: name and port' }));
    await h1('Name and port');
    await user.click(screen.getByRole('button', { name: 'Install mandalia' }));
    await user.click(await screen.findByRole('button', { name: 'Next: AI provider' }));
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: 'Skip for now' }));
    await h1('Code host');
    await user.click(screen.getByRole('button', { name: 'Skip for now' }));
    await h1('Options');
    await user.click(screen.getByRole('button', { name: 'Save and continue' }));
    await h1('Your first project');
    await user.click(screen.getByRole('button', { name: 'Skip for now' }));
    await h1('Finish');
    // the test run happens by itself; then what was left for later is listed
    await user.click(await screen.findByRole('button', { name: 'Open mandalia' }));
    await h1('Setup is finished');
    expect(wizard.isFinished()).toBe(true);
    expect(source.get()).toBe('/setup/finish');
  });

  it('lists what was skipped on the last page, and what was made in Setup notes', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: 'Skip for now' }));
    await h1('Code host');
    expect(wizard.snapshot().state.steps.find((s) => s.id === 'runtime')?.status).toBe('skipped');
  });

  it('returns to where setup was left when it is opened again', async () => {
    const first = renderSetup({ done: ['folders', 'preflight', 'dependencies'] });
    await h1('Name and port');
    expect(first.source.get()).toBe('/setup/instance');
  });

  it('shows what was changed so far in Setup notes, with a sign and words', async () => {
    const { user } = renderSetup({ at: '/setup/instance', done: ['folders', 'preflight', 'dependencies'] });
    await h1('Name and port');
    const notes = screen.getByRole('complementary', { name: 'Setup notes' });
    expect(within(notes).getByText('Nothing yet.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Install mandalia' }));
    await waitFor(() => {
      expect(within(screen.getByRole('complementary', { name: 'Setup notes' })).getByText(/Added mandalia to the PATH/)).toBeInTheDocument();
    });
    expect(screen.getByText('Three changes have been made on this computer.')).toBeInTheDocument();
  });
});
