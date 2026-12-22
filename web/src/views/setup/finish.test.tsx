// enforces: U4 (an empty page says what to do first, with one button; an error says what to do), U5, A21
// Spec 10 section 3.9: the test run, the report, what was left for later, and the keys to cancel.
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderSetup } from './test-harness.tsx';

const h1 = (name: string | RegExp): Promise<HTMLElement> => screen.findByRole('heading', { level: 1, name });
const ALL = ['folders', 'preflight', 'dependencies', 'instance', 'runtime', 'forge', 'runners', 'look', 'project'] as const;

describe('Finish', () => {
  it('runs the test by itself, then says where the report is and has one button', async () => {
    renderSetup({ at: '/setup/finish', done: ALL });
    await h1('Finish');
    expect(await screen.findByText('One request went from asked to published.')).toBeInTheDocument();
    expect(screen.getByText('The report is saved here:')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open mandalia' })).toBeInTheDocument();
  });

  it('lists what was skipped, and each key with how to cancel it', async () => {
    const { user } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: /^API key/ }));
    await user.type(screen.getByLabelText('API key'), 'sk-abc');
    await user.click(screen.getByRole('button', { name: 'Test and save' }));
    await screen.findByText('API key (main)');
    await user.click(screen.getByRole('button', { name: 'Save and continue' }));
    await h1('Code host');
    await user.click(screen.getByRole('button', { name: 'Skip for now' }));
    await h1('Options');
    await user.click(screen.getByRole('button', { name: 'Save and continue' }));
    await h1('Your first project');
    await user.click(screen.getByRole('button', { name: 'Skip for now' }));
    await h1('Finish');
    const stored = await screen.findByRole('region', { name: 'Keys that were stored' });
    expect(within(stored).getByText(/main, fingerprint ab12cd34\. To cancel it: the provider's console, under API keys/)).toBeInTheDocument();
    const left = screen.getByRole('region', { name: 'Left for later' });
    expect(within(left).getByText('Code host')).toBeInTheDocument();
    expect(within(left).getByText('Your first project')).toBeInTheDocument();
    expect(within(left).queryByText('AI provider')).toBeNull();
  });

  it('says what stopped, what to do, and offers to check again', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/finish', done: ALL, prove: 'fail' });
    await h1('Finish');
    expect(await screen.findByText('One of the checks did not pass.')).toBeInTheDocument();
    expect(screen.getByText('The test run stopped at the check step.')).toBeInTheDocument();
    expect(screen.getByText('Run it again.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Open mandalia' })).toBeNull();
    wizard.knobs.prove = 'pass';
    await user.click(screen.getAllByRole('button', { name: /^(Try again|Check again)$/ })[0] ?? screen.getByRole('button', { name: 'Check again' }));
    await screen.findByRole('button', { name: 'Open mandalia' });
  });

  it('says what happened, and ends setup, when the last button is pressed', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/finish', done: ALL });
    await user.click(await screen.findByRole('button', { name: 'Open mandalia' }));
    await h1('Setup is finished');
    expect(wizard.isFinished()).toBe(true);
    expect(screen.getByRole('button', { name: 'Open mandalia' })).toBeInTheDocument();
  });
});

describe('The empty pages', () => {
  it('says what to do first on the system check when nothing was found, with one button', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/preflight', done: ['folders'], emptyChecks: true });
    await h1('Check this computer');
    expect(await screen.findByText('Nothing has been checked yet.')).toBeInTheDocument();
    const buttons = screen.getAllByRole('button', { name: 'Check this computer' });
    expect(buttons).toHaveLength(1);
    wizard.knobs.emptyChecks = false;
    await user.click(buttons[0] ?? screen.getByRole('button', { name: 'Check this computer' }));
    await screen.findByRole('button', { name: 'Next: what mandalia needs' });
  });
});
