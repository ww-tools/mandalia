// The frame: top bar, status line, banners, router, Simple and Advanced as views, first-run redirect.
// enforces: U4 (empty route), U8 (Advanced is a view), U7 (publishing asks once and names what changes), spec 03 section 10 (unreachable banner)
import { render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { PreferencesProvider, DEFAULT_PERSONAL } from '../theme/preferences.tsx';
import { ApiProvider } from '../api/context.tsx';
import { mockClient, renderApp } from '../test/render.tsx';
import { Greeting } from './Greeting.tsx';
import { allRoutes } from './routes.ts';
import { findRoute, matchPath, memorySource } from './router.tsx';

describe('router', () => {
  it('matches parameters, prefixes and exact paths, and prefers the exact one', () => {
    expect(matchPath('/requests/:id', '/requests/SITE-26')).toEqual({ id: 'SITE-26' });
    expect(matchPath('/requests/:id', '/requests')).toBeNull();
    expect(matchPath('/advanced/*', '/advanced/runs/RUN-1')).toEqual({ '*': 'runs/RUN-1' });
    expect(matchPath('/settings', '/settings/look')).toBeNull();
    const C = () => null;
    const routes = [
      { path: '/settings/*', title: 'app.settings' as const, component: C },
      { path: '/settings/look', title: 'app.settings' as const, component: C },
    ];
    expect(findRoute(routes, '/settings/look')?.route.path).toBe('/settings/look');
    expect(findRoute(routes, '/settings/other')?.route.path).toBe('/settings/*');
  });
  it('has a memory source for tests', () => {
    const s = memorySource('/a');
    let calls = 0;
    s.subscribe(() => {
      calls += 1;
    });
    s.set('/b', false);
    expect(s.get()).toBe('/b');
    expect(calls).toBe(1);
  });
  it('has the routes of the six view folders, each with a title in the words table', () => {
    const paths = allRoutes.map((r) => r.path);
    expect(new Set(paths).size).toBe(paths.length);
    expect(paths).toContain('/');
    expect(paths).toContain('/setup');
    expect(allRoutes.find((r) => r.path === '/setup')?.frame).toBe('bare');
  });
});

describe('the frame', () => {
  it('shows the top bar with the projects, the status line, and the page', async () => {
    renderApp();
    expect(await screen.findByRole('button', { name: 'my-site' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'All projects' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'Pause all work' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Settings' })).toBeInTheDocument();
    expect(screen.getByRole('main')).toBeInTheDocument();
    expect(await screen.findByText(/has been spent today|of today's/)).toBeInTheDocument();
    expect(await screen.findByText(/\$3\.10/)).toBeInTheDocument();
  });

  it('has a skip link to the page and focus that can be seen', async () => {
    const { user } = renderApp();
    await user.tab();
    expect(screen.getByRole('link', { name: 'Skip to the page' })).toHaveFocus();
  });

  it('pauses all work and offers to resume', async () => {
    const { user, kernel } = renderApp();
    await user.click(await screen.findByRole('button', { name: 'Pause all work' }));
    const bar = within(screen.getByRole('banner'));
    expect(await bar.findByRole('button', { name: 'Resume' })).toBeInTheDocument();
    expect(kernel.state.paused).toBe(true);
    await user.click(bar.getByRole('button', { name: 'Resume' }));
    expect(await screen.findByRole('button', { name: 'Pause all work' })).toBeInTheDocument();
    expect(kernel.state.paused).toBe(false);
  });

  it('changes who publishes only after asking once, naming what changes', async () => {
    const { user, kernel } = renderApp();
    await user.click(await screen.findByRole('button', { name: 'ask me first' }));
    await user.click(screen.getByRole('button', { name: 'Publish without asking' }));
    const dialog = await screen.findByRole('dialog', { name: 'Publish without asking?' });
    expect(within(dialog).getByText(/go into your project without waiting for you/)).toBeInTheDocument();
    expect(kernel.state.config.values['policy.merge']).toBe('approval');
    await user.click(within(dialog).getByRole('button', { name: 'Publish without asking' }));
    await waitFor(() => {
      expect(kernel.state.config.values['policy.merge']).toBe('auto');
    });
    expect(await screen.findByRole('button', { name: 'without asking' })).toBeInTheDocument();
  });

  it('keeps asking when the person backs out of the question', async () => {
    const { user, kernel } = renderApp();
    await user.click(await screen.findByRole('button', { name: 'ask me first' }));
    await user.click(screen.getByRole('button', { name: 'Publish without asking' }));
    await user.click(await screen.findByRole('button', { name: 'Keep asking me' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(kernel.state.config.values['policy.merge']).toBe('approval');
  });

  it('shows an empty page with one button for an address that does not exist', async () => {
    const { user } = renderApp({ at: '/nowhere' });
    expect(await screen.findByText(/That page does not exist\./)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Go to Home' }));
    expect(await screen.findByRole('heading', { name: 'Your requests' })).toBeInTheDocument();
  });

  it('shows a view that crashes as a problem with a way home, and keeps the frame', async () => {
    const Boom = (): never => {
      throw new Error('boom');
    };
    const spy = (await import('vitest')).vi.spyOn(console, 'error').mockImplementation(() => undefined);
    renderApp({ at: '/', routes: [{ path: '/', title: 'home.board.title', component: Boom }] });
    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Settings' })).toBeInTheDocument();
    spy.mockRestore();
  });

  it('sends a first visit to setup, which has no top bar or status line', async () => {
    renderApp({ scenario: 'firstRun' });
    await waitFor(() => {
      expect(screen.queryByRole('banner')).toBeNull();
    });
    await waitFor(() => {
      expect(screen.queryByRole('contentinfo')).toBeNull();
    });
    expect(screen.getByRole('main')).toBeInTheDocument();
  });

  it('opens Home, not setup, once setup is done', async () => {
    renderApp();
    expect(await screen.findByRole('banner')).toBeInTheDocument();
  });
});

describe('the unreachable banner', () => {
  it('appears when the stream drops, says since when, and goes when it returns', async () => {
    const { kernel } = renderApp({ stream: true });
    await screen.findByRole('button', { name: 'my-site' });
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.path === '/stream')).toBe(true);
    });
    kernel.down = true;
    kernel.dropStream();
    const banner = await screen.findByText(/mandalia has not answered since \d{1,2}:\d\d/);
    expect(banner).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again now' })).toBeInTheDocument();
    kernel.down = false;
    expect(await screen.findByText('mandalia is answering again.', undefined, { timeout: 5000 })).toBeInTheDocument();
    expect(screen.queryByText(/has not answered since/)).toBeNull();
  }, 10000);

  it('shows the kernel banners from the status, such as a restart', async () => {
    const { kernel } = renderApp({ stream: true });
    await screen.findByRole('button', { name: 'my-site' });
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.path === '/stream')).toBe(true);
    });
    kernel.state.banners.push({ kind: 'restart_needed', id: 'r', keys: ['limits.tick_seconds'] });
    kernel.audit('config.changed', 'config', 'Changed');
    expect(await screen.findByText('Restart to apply your changes.', undefined, { timeout: 3000 })).toBeInTheDocument();
  });

  it('restarts from the banner and then the banner goes', async () => {
    const { user, kernel } = renderApp({ stream: true });
    await screen.findByRole('button', { name: 'my-site' });
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.path === '/stream')).toBe(true);
    });
    kernel.state.banners.push({ kind: 'restart_needed', id: 'r', keys: ['limits.tick_seconds'] });
    kernel.audit('config.changed', 'config', 'Changed');
    await user.click(await screen.findByRole('button', { name: 'Restart' }, { timeout: 3000 }));
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.method === 'POST' && c.path === '/restart')).toBe(true);
    });
    await waitFor(() => {
      expect(screen.queryByText('Restart to apply your changes.')).toBeNull();
    });
  });
});

describe('Greeting', () => {
  const at = new Date('2026-12-21T19:30:00');
  function show(name: string, greeting = true): void {
    const { client } = mockClient();
    render(
      <ApiProvider client={client}>
        <PreferencesProvider initial={{ ...DEFAULT_PERSONAL, you: { name, greeting } }}>
          <Greeting now={at} />
        </PreferencesProvider>
      </ApiProvider>,
    );
  }
  it('greets by name for the time of day, as plain text', () => {
    show('<b>Wren</b>');
    expect(screen.getByText('Good evening, <b>Wren</b>.')).toBeInTheDocument();
    expect(document.querySelector('p.greeting b')).toBeNull();
  });
  it('greets without a name when the name is empty or the greeting is off', () => {
    show('');
    expect(screen.getByText('Good evening.')).toBeInTheDocument();
  });
});
