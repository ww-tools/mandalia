// enforces: U4 (every failure says what happened and what it means, and has a button), U6 (nothing is lost by a click),
// spec 10 section 1: closing the window never undoes anything and never cuts a running step short; opening again returns
// to the same page. Section 9: a closed window.
import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderSetup } from './test-harness.tsx';

const h1 = (name: string | RegExp): Promise<HTMLElement> => screen.findByRole('heading', { level: 1, name });
const INSTALLED = ['folders', 'preflight', 'dependencies'] as const;

describe('When setup cannot be reached', () => {
  it('says that setup is not answering, keeps nothing lost, and carries on when it is back', async () => {
    const { user, wizard, source } = renderSetup({ at: '/setup/instance', done: INSTALLED });
    await h1('Name and port');
    wizard.setDown(true);
    await user.click(screen.getByRole('button', { name: 'Install mandalia' }));
    expect(await screen.findByRole('heading', { name: 'Setup is not answering.' })).toBeInTheDocument();
    expect(screen.getByText('If its window was closed, nothing is lost. Everything you chose is kept.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Close and continue later' })).toBeNull();
    wizard.setDown(false);
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await h1('Name and port');
    expect(source.get()).toBe('/setup/instance');
  });

  it('says so when setup is not answering from the start', async () => {
    const wizardless = renderSetup({ at: '/setup/welcome', done: [] });
    await h1('Welcome to mandalia');
    wizardless.unmount();
    const down = renderSetup({ at: '/setup/welcome' });
    down.wizard.setDown(true);
    down.unmount();
    const again = renderSetup({ wizard: down.wizard, at: '/setup/welcome' });
    expect(await screen.findByRole('heading', { name: 'Setup is not answering.' })).toBeInTheDocument();
    again.wizard.setDown(false);
    await again.user.click(screen.getByRole('button', { name: 'Try again' }));
    await h1('Welcome to mandalia');
  });

  it('says that this window lost its link when the session is no longer its own', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/instance', done: INSTALLED });
    await h1('Name and port');
    wizard.setSignedOut(true);
    await user.click(screen.getByRole('button', { name: 'Install mandalia' }));
    expect(await screen.findByRole('heading', { name: 'This window lost its link to setup.' })).toBeInTheDocument();
    expect(screen.getByText('Setup may have been opened again somewhere else. Your answers are kept.')).toBeInTheDocument();
    wizard.setSignedOut(false);
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await h1('Name and port');
  });
});

describe('Close and continue later', () => {
  it('keeps what was typed, undoes nothing, and opens again on the same page', async () => {
    const first = renderSetup({ at: '/setup/instance', done: INSTALLED });
    await h1('Name and port');
    const name = screen.getByLabelText('Name');
    await first.user.clear(name);
    await first.user.type(name, 'work');
    await first.user.click(screen.getByRole('button', { name: 'Close and continue later' }));
    await h1('Setup is paused');
    expect(screen.getByText(/Nothing was undone\./)).toBeInTheDocument();
    expect(first.wizard.snapshot().state.answers.instance.name).toBe('work');
    first.unmount();
    // the window is opened again
    const second = renderSetup({ wizard: first.wizard, at: '/setup' });
    await h1('Name and port');
    expect(second.source.get()).toBe('/setup/instance');
    expect(screen.getByLabelText('Name')).toHaveValue('work');
  });

  it('carries on from the paused page with one button', async () => {
    const { user } = renderSetup({ at: '/setup/instance', done: INSTALLED });
    await h1('Name and port');
    await user.click(screen.getByRole('button', { name: 'Close and continue later' }));
    await h1('Setup is paused');
    await user.click(screen.getByRole('button', { name: 'Carry on with setup' }));
    await h1('Name and port');
  });

  it('says so when the last changes on the page could not be kept', async () => {
    const { user } = renderSetup({ at: '/setup/instance', done: INSTALLED });
    await h1('Name and port');
    const name = screen.getByLabelText('Name');
    await user.clear(name);
    await user.type(name, 'Not A Name');
    await user.click(screen.getByRole('button', { name: 'Close and continue later' }));
    await h1('Setup is paused');
    expect(screen.getByText('The last changes on that page were not kept.')).toBeInTheDocument();
  });

  it('does not cut a running step short, and a window opened on a running step follows it', async () => {
    const first = renderSetup({ at: '/setup/instance', done: INSTALLED, ticks: 6 });
    await h1('Name and port');
    await first.user.click(screen.getByRole('button', { name: 'Install mandalia' }));
    await first.user.click(screen.getByRole('button', { name: 'Close and continue later' }));
    expect(screen.queryByRole('heading', { name: 'Setup is paused' })).toBeNull();
    await screen.findByRole('button', { name: 'Next: AI provider' });
    first.unmount();

    const running = renderSetup({ at: '/setup/preflight', done: ['folders'], ticks: 6 });
    await running.wizard.client.run('preflight');
    running.unmount();
    renderSetup({ wizard: running.wizard, at: '/setup/preflight' });
    expect(await screen.findByText('Working. Watch for a question from your computer.')).toBeInTheDocument();
    await screen.findByRole('button', { name: 'Next: what mandalia needs' });
  });
});

describe('Back', () => {
  it('says that it never undoes a change already made, and calls nothing', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/instance', done: INSTALLED });
    await h1('Name and port');
    await user.click(screen.getByRole('button', { name: 'Install mandalia' }));
    await screen.findByRole('button', { name: 'Next: AI provider' });
    expect(screen.getByText('Going back only changes an answer. It never undoes a change already made on this computer.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Back' })).toHaveAccessibleDescription(/never undoes a change already made/);
    const before = wizard.calls.length;
    await user.click(screen.getByRole('button', { name: 'Back' }));
    await h1('What mandalia needs');
    // the only things asked for are the checks the earlier page runs when it opens, and none of them change the computer
    const after = wizard.calls.slice(before).map((c) => c.path);
    expect(after).not.toContain('/api/install');
    expect(after).not.toContain('/api/credential/remove');
    expect(wizard.snapshot().changes.length).toBeGreaterThan(0);
  });
});
