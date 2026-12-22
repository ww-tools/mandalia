// enforces: U4 (every failure has its button), A21 (a number outside its range is said in plain words), and the
// review fixes: a lost connection is never taken for a pass, each page starts with its heading in focus, a slow
// folder list never replaces a newer one.
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { WizardError } from './client.ts';
import type { Listing } from './types.ts';
import { renderSetup } from './test-harness.tsx';

const h1 = (name: string | RegExp): Promise<HTMLElement> => screen.findByRole('heading', { level: 1, name });
const INSTALLED = ['folders', 'preflight', 'dependencies'] as const;

describe('Review fixes', () => {
  it('does not move on when the connection is lost while a step is being waited for', async () => {
    const { user, wizard, source } = renderSetup({ at: '/setup/folders' });
    await h1('Where should things go?');
    let down = false;
    const run = wizard.client.run.bind(wizard.client);
    const state = wizard.client.state.bind(wizard.client);
    wizard.client.run = async (step) => {
      await run(step);
      down = true;
    };
    wizard.client.state = async () => {
      if (down) throw new WizardError('unreachable', '', 0);
      return state();
    };
    await user.click(screen.getByRole('button', { name: 'Check these folders' }));
    expect(await screen.findByRole('heading', { name: 'Setup is not answering.' })).toBeInTheDocument();
    expect(source.get()).toBe('/setup/folders');
    down = false;
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await h1('Where should things go?');
    expect(source.get()).toBe('/setup/folders');
  });

  it('puts focus on the heading of the next page even when two pages share a form', async () => {
    const { user } = renderSetup({ at: '/setup/runtime', done: [...INSTALLED, 'instance'] });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: 'Skip for now' }));
    expect(await h1('Code host')).toHaveFocus();
  });

  it('puts focus on the heading of the finished and paused screens', async () => {
    const { user } = renderSetup({ at: '/setup/instance', done: INSTALLED });
    await h1('Name and port');
    await user.click(screen.getByRole('button', { name: 'Close and continue later' }));
    expect(await h1('Setup is paused')).toHaveFocus();
  });

  it('asks for a port in range before installing, and says why in the field', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/instance', done: INSTALLED });
    await h1('Name and port');
    const port = screen.getByLabelText('Port');
    await user.clear(port);
    await user.type(port, '80');
    expect(screen.getByText('Write a whole number from 1024 to 65535.')).toBeInTheDocument();
    const before = wizard.calls.length;
    await user.click(screen.getByRole('button', { name: 'Install mandalia' }));
    expect(port).toHaveFocus();
    expect(wizard.calls.slice(before).map((c) => c.path)).not.toContain('/api/run');
  });

  it('offers Try again when another step is still running', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/instance', done: INSTALLED });
    await h1('Name and port');
    wizard.failNext('/api/answers', 409);
    await user.click(screen.getByRole('button', { name: 'Install mandalia' }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByText('Another step is still running.')).toBeInTheDocument();
    await user.click(within(alert).getByRole('button', { name: 'Try again' }));
    await screen.findByRole('button', { name: 'Next: AI provider' });
  });

  it('keeps the newest folder list when an older, slower one answers last', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/folders' });
    await h1('Where should things go?');
    const folders = wizard.client.folders.bind(wizard.client);
    let release: () => void = () => undefined;
    const slow = new Promise<void>((resolve) => {
      release = resolve;
    });
    wizard.client.folders = async (path): Promise<Listing> => {
      const listing = await folders(path);
      if (path === 'C:\\Users\\you') await slow;
      return listing;
    };
    const choose = screen.getAllByRole('button', { name: 'Choose a folder' })[0];
    if (choose === undefined) throw new Error('no button');
    await user.click(choose);
    const dialog = await screen.findByRole('dialog');
    await within(dialog).findByRole('button', { name: 'Your user folder' });
    await user.click(within(dialog).getByRole('button', { name: 'Your user folder' }));
    await user.click(within(dialog).getByRole('button', { name: 'Drive C:' }));
    await within(dialog).findByText('You are in C:\\.');
    release();
    await waitFor(() => {
      expect(within(dialog).getByText('You are in C:\\.')).toBeInTheDocument();
    });
    expect(within(dialog).queryByText('You are in C:\\Users\\you.')).toBeNull();
  });
});
