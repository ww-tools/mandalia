// enforces: U4 (what happened, what it means, a button for the fix), U6 (nothing runs with extra rights unasked),
// spec 10 section 1 (administrator rights, restarts, live output) and section 9 (a refused elevation, a restart in the middle).
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderSetup } from './test-harness.tsx';

const h1 = (name: string | RegExp): Promise<HTMLElement> => screen.findByRole('heading', { level: 1, name });

describe('What mandalia needs', () => {
  it('finds the engine running, and says so', async () => {
    renderSetup({ at: '/setup/dependencies', done: ['folders', 'preflight'] });
    await h1('What mandalia needs');
    expect(await screen.findByText('Container Engine is installed and running.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Next: name and port' })).toBeInTheDocument();
  });

  it('names each action, the licence and the administrator, and asks for a yes before it runs anything', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/dependencies', engine: 'missing', done: ['folders', 'preflight'] });
    await h1('What mandalia needs');
    expect(await screen.findByText('Container Engine is not on this computer yet.')).toBeInTheDocument();
    expect(screen.getAllByText('Turn on the Linux subsystem. Runs with administrator rights.').length).toBeGreaterThan(0);
    expect(screen.getByText(/ask for an administrator's yes before this runs/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Read the Container Engine licence' })).toHaveAttribute('href', 'https://example.com/licence');
    // a missing engine is not a surprise error: the page shows what to do, not "a check did not pass"
    expect(screen.queryByText('One of the checks did not pass.')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Install Container Engine' }));
    expect(await screen.findByText('The licence is not accepted yet.')).toBeInTheDocument();
    expect(wizard.calls.some((c) => c.path === '/api/install')).toBe(false);
    expect(screen.getByLabelText('I have read and accept the Container Engine licence.')).toHaveFocus();
  });

  it('shows live output while it installs, then carries on', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/dependencies', engine: 'missing', done: ['folders', 'preflight'], ticks: 4 });
    await h1('What mandalia needs');
    await user.click(await screen.findByLabelText('I have read and accept the Container Engine licence.'));
    await user.click(screen.getByRole('button', { name: 'Install Container Engine' }));
    const log = await screen.findByRole('log', { name: 'Progress' });
    await waitFor(() => {
      expect(log.textContent).toMatch(/Started install/);
    });
    await waitFor(() => {
      expect(screen.getByRole('log', { name: 'Progress' }).textContent).toMatch(/Working on install \(2 of 4\)/);
    });
    await screen.findByRole('button', { name: 'Next: name and port' });
    expect(JSON.parse(wizard.calls.find((c) => c.path === '/api/install')?.body ?? '{}')).toEqual({ accept_terms: true });
    expect(within(screen.getByRole('complementary', { name: 'Setup notes' })).getByText('Installed Container Engine')).toBeInTheDocument();
  });

  it('says what happened and offers to try again when the administrator prompt is refused', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/dependencies', engine: 'missing', elevation: 'refused', done: ['folders', 'preflight'] });
    await h1('What mandalia needs');
    await user.click(await screen.findByLabelText('I have read and accept the Container Engine licence.'));
    await user.click(screen.getByRole('button', { name: 'Install Container Engine' }));
    expect(await screen.findByText('Setup did not get permission.')).toBeInTheDocument();
    expect(screen.getByText(/it was not given\. Nothing was changed\./)).toBeInTheDocument();
    expect(wizard.snapshot().changes).toEqual([]);
    expect(screen.getByText('Nothing on this computer has been changed yet.')).toBeInTheDocument();
    wizard.knobs.elevation = 'granted';
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await screen.findByRole('button', { name: 'Next: name and port' });
    expect(screen.queryByText('Setup did not get permission.')).toBeNull();
  });

  it('starts an engine that is installed but not running, with no licence to accept', async () => {
    const { user } = renderSetup({ at: '/setup/dependencies', engine: 'stopped', done: ['folders', 'preflight'] });
    await h1('What mandalia needs');
    expect(await screen.findByText('Container Engine is installed but not running.')).toBeInTheDocument();
    expect(screen.queryByLabelText(/I have read and accept/)).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Start Container Engine' }));
    await screen.findByRole('button', { name: 'Next: name and port' });
  });

  it('offers a restart when the engine needs one, and carries on by itself afterwards', async () => {
    const { user } = renderSetup({ at: '/setup/dependencies', engine: 'restart', done: ['folders', 'preflight'] });
    await h1('What mandalia needs');
    await user.click(await screen.findByLabelText('I have read and accept the Container Engine licence.'));
    await user.click(screen.getByRole('button', { name: 'Install Container Engine' }));
    const offer = await screen.findByRole('region', { name: 'Your computer needs a restart' });
    expect(screen.getByText('Container Engine is waiting for a restart.')).toBeInTheDocument();
    // a question is answered with buttons, and the recommended one is marked (U5)
    const now = within(offer).getByRole('button', { name: 'Restart now' });
    expect(now).toHaveAccessibleDescription('Your computer restarts. Save your other work first.');
    expect(within(offer).getByText('Recommended')).toBeInTheDocument();
    expect(within(offer).getByRole('button', { name: 'Later' })).toBeInTheDocument();
    await user.click(now);
    expect(await screen.findByText('Waiting for your computer to restart.')).toBeInTheDocument();
    expect(screen.getByText(/carries on by itself when it is back/)).toBeInTheDocument();
    // the same page, after the computer is back
    await h1('What mandalia needs');
    expect(await screen.findByText('Container Engine is installed and running.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Next: name and port' })).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Your computer needs a restart' })).toBeNull();
  });

  it('pauses setup, undoing nothing, when "Later" is chosen', async () => {
    const { user } = renderSetup({ at: '/setup/dependencies', engine: 'restart', done: ['folders', 'preflight'] });
    await h1('What mandalia needs');
    await user.click(await screen.findByLabelText('I have read and accept the Container Engine licence.'));
    await user.click(screen.getByRole('button', { name: 'Install Container Engine' }));
    await user.click(await screen.findByRole('button', { name: 'Later' }));
    await h1('Setup is paused');
    expect(screen.getByText(/Nothing was undone\./)).toBeInTheDocument();
  });

  it('says so, with a button, when setup cannot ask for the restart itself', async () => {
    const { user } = renderSetup({ at: '/setup/dependencies', engine: 'restart', noRestartAddress: true, done: ['folders', 'preflight'] });
    await h1('What mandalia needs');
    await user.click(await screen.findByLabelText('I have read and accept the Container Engine licence.'));
    await user.click(screen.getByRole('button', { name: 'Install Container Engine' }));
    await user.click(await screen.findByRole('button', { name: 'Restart now' }));
    expect(await screen.findByText('Setup could not restart your computer.')).toBeInTheDocument();
    expect(screen.getByText('Restart it yourself. Setup carries on from this page afterwards.')).toBeInTheDocument();
  });
});
