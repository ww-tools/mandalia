// Behaviour that crosses views, in the whole frame: the project filter in the top bar reaches the board, Needs you and
// Activity together; a request chosen on the board narrows Activity; Pause and Resume reach Home; a change of look swaps
// one stylesheet and reads nothing again.
// enforces: spec 14 section 4 (one filter for the board, Needs you and Activity), U8 (one frame for Simple and Advanced), spec 10 section 3.7 (look applies at once)
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderApp } from '../test/render.tsx';

async function ready(): Promise<void> {
  await screen.findByRole('list', { name: 'Asked' });
  await screen.findByRole('complementary', { name: 'Activity' });
}

describe('the project filter', () => {
  it('narrows the board, Needs you and Activity together, and goes back to all projects', async () => {
    const { user } = renderApp();
    await ready();
    const bar = screen.getByRole('navigation', { name: 'Projects' });
    const board = (): HTMLElement => screen.getByRole('main');
    expect(within(board()).getByText('Four things are waiting for you')).toBeInTheDocument();

    await user.click(within(bar).getByRole('button', { name: 'shop-api' }));
    // Needs you: only what is on shop-api
    await waitFor(() => {
      expect(within(board()).queryByText('Four things are waiting for you')).toBeNull();
    });
    expect(within(board()).getByText(/Which currency should prices be shown in\?/)).toBeInTheDocument();
    expect(within(board()).queryByText(/New header colours/)).toBeNull();
    // the board: only shop-api requests
    const asked = screen.getByRole('list', { name: 'Asked' });
    expect(within(asked).getByRole('button', { name: /Prices in two currencies/ })).toBeInTheDocument();
    const building = screen.getByRole('list', { name: 'Building' });
    expect(within(building).getByRole('button', { name: /Refund endpoint/ })).toBeInTheDocument();
    expect(within(building).queryByRole('button', { name: /Rewrite the getting-started page/ })).toBeNull();
    // Activity: only shop-api lines
    const activity = screen.getByRole('complementary', { name: 'Activity' });
    await within(activity).findByText(/started Refund endpoint on shop-api/);
    expect(within(activity).queryByText(/ran the tests in my-site/)).toBeNull();

    await user.click(within(bar).getByRole('button', { name: 'All projects' }));
    expect(await within(board()).findByText('Four things are waiting for you')).toBeInTheDocument();
    expect(await within(activity).findByText(/ran the tests in my-site/)).toBeInTheDocument();
  });

  it('asks every request on the chosen project, and keeps asking on it', async () => {
    const { user, kernel } = renderApp();
    await ready();
    await user.click(within(screen.getByRole('navigation', { name: 'Projects' })).getByRole('button', { name: 'docs' }));
    // the project is chosen already, so the box does not ask which
    expect(screen.queryByLabelText('For which project?')).toBeNull();
    await user.type(screen.getByLabelText('What should be made next?'), 'add a search page to the documentation site');
    await user.click(screen.getByRole('button', { name: 'Add request' }));
    await screen.findByRole('region', { name: 'The draft' });
    const sent = kernel.calls.find((c) => c.method === 'POST' && c.path === '/drafts');
    expect(sent?.body).toMatchObject({ project: 'docs' });
  });
});

describe('choosing a request on the board', () => {
  it('shows only its activity, offers Show the change, and opens the request', async () => {
    const { user } = renderApp();
    await ready();
    const building = screen.getByRole('list', { name: 'Building' });
    await user.click(within(building).getByRole('button', { name: /Refund endpoint/ }));
    const activity = screen.getByRole('complementary', { name: 'Activity' });
    await within(activity).findByText(/started Refund endpoint on shop-api/);
    expect(within(activity).queryByText(/ran the tests in my-site/)).toBeNull();
    expect(within(activity).getByText('Showing only Refund endpoint.')).toBeInTheDocument();
    await user.click(within(building).getByRole('button', { name: 'Show the change' }));
    expect(await screen.findByRole('heading', { level: 1, name: /Refund endpoint/ })).toBeInTheDocument();
  });

  it('lets go of the choice when another project is chosen', async () => {
    const { user } = renderApp();
    await ready();
    await user.click(within(screen.getByRole('list', { name: 'Building' })).getByRole('button', { name: /Refund endpoint/ }));
    await user.click(within(screen.getByRole('navigation', { name: 'Projects' })).getByRole('button', { name: 'my-site' }));
    const activity = screen.getByRole('complementary', { name: 'Activity' });
    await waitFor(() => {
      expect(within(activity).queryByText('Showing only Refund endpoint.')).toBeNull();
    });
  });
});

describe('Pause and Resume', () => {
  it('stops new work, says so on Home with a Resume button, and starts it again', async () => {
    const { user, kernel } = renderApp();
    await ready();
    await user.click(screen.getByRole('button', { name: 'Pause all work' }));
    await waitFor(() => {
      expect(kernel.state.paused).toBe(true);
    });
    const notice = await screen.findByRole('region', { name: 'All work is paused.' });
    expect(within(notice).getByText(/Nothing new starts until you resume/)).toBeInTheDocument();
    await user.click(within(notice).getByRole('button', { name: 'Resume' }));
    await waitFor(() => {
      expect(kernel.state.paused).toBe(false);
    });
    expect(screen.queryByRole('region', { name: 'All work is paused.' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Pause all work' })).toBeInTheDocument();
  });

  it('shows a paused kernel on a different page too, with the same button in the top bar', async () => {
    const { user } = renderApp({ scenario: 'paused', at: '/projects' });
    const bar = await screen.findByRole('banner');
    expect(await within(bar).findByRole('button', { name: 'Resume' })).toBeInTheDocument();
    await user.click(within(bar).getByRole('button', { name: 'Resume' }));
    expect(await within(bar).findByRole('button', { name: 'Pause all work' })).toBeInTheDocument();
  });
});

describe('the look', () => {
  it('swaps one stylesheet and reads nothing again', async () => {
    const { user, kernel } = renderApp({ at: '/settings/look' });
    await screen.findByRole('heading', { level: 2, name: 'Look' });
    const style = (): HTMLElement | null => document.getElementById('ui-pack');
    await waitFor(() => {
      expect(style()?.textContent?.length ?? 0).toBeGreaterThan(100);
    });
    const before = style()?.textContent ?? '';
    const reads = kernel.calls.filter((c) => c.method === 'GET').length;
    await user.click(await screen.findByLabelText('Gold and rose'));
    await waitFor(() => {
      expect(document.documentElement.getAttribute('data-pack')).toBe('gold-and-rose-day');
    });
    expect(document.querySelectorAll('style#ui-pack')).toHaveLength(1);
    expect(style()?.textContent).not.toBe(before);
    await user.click(screen.getByLabelText('By lamplight'));
    await waitFor(() => {
      expect(document.documentElement.getAttribute('data-pack')).toBe('gold-and-rose-lamplight');
    });
    expect(document.documentElement.getAttribute('data-mode')).toBe('eve');
    expect(document.querySelectorAll('style#ui-pack')).toHaveLength(1);
    // saved as it was chosen, and no page data was asked for again
    await waitFor(() => {
      expect(kernel.state.personal.look.colours).toBe('gold-and-rose');
    });
    expect(kernel.calls.filter((c) => c.method === 'GET').length).toBe(reads);
  });
});
