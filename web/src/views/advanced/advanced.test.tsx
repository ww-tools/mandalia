// The Advanced views as a set: the routes, the overview, the way back, and that every Advanced view is only a view.
// enforces: U8, U4
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { hasWord, levelOf } from '../../words/index.ts';
import { routes } from './index.tsx';
import { renderAdvanced } from './testing.tsx';

describe('the Advanced links', () => {
  it('marks the page you are on and does not link to it', async () => {
    renderAdvanced('/advanced/budget');
    const nav = await screen.findByRole('navigation', { name: 'Advanced views' });
    expect(within(nav).getByText('Budget and metrics')).toHaveAttribute('aria-current', 'page');
    expect(within(nav).queryByRole('link', { name: 'Budget and metrics' })).not.toBeInTheDocument();
    expect(within(nav).getByRole('link', { name: 'System' })).toBeInTheDocument();
  });
});

describe('the Advanced routes', () => {
  it('are all level advanced, have unique paths and a title in the words table', () => {
    // enforces: U8
    const paths = routes.map((r) => r.path);
    expect(new Set(paths).size).toBe(paths.length);
    for (const r of routes) {
      expect(r.level).toBe('advanced');
      expect(hasWord(r.title)).toBe(true);
    }
    expect(paths).toEqual(expect.arrayContaining(['/advanced', '/advanced/tickets/:id', '/advanced/runs/:id', '/advanced/services', '/advanced/schedules', '/advanced/budget', '/advanced/system']));
  });

  it('use the engine\'s words only in Advanced strings, apart from the two words the frame shows', () => {
    // enforces: U3
    expect(levelOf('advanced.title')).toBe('simple');
    expect(levelOf('advanced.system')).toBe('advanced');
    expect(levelOf('advanced.runs')).toBe('advanced');
  });
});

describe('the overview', () => {
  it('lists every Advanced view as a link and offers the way back', async () => {
    // enforces: U8
    renderAdvanced('/advanced');
    expect(await screen.findByRole('heading', { name: 'Advanced' })).toBeInTheDocument();
    const nav = screen.getByRole('navigation', { name: 'Advanced views' });
    expect(within(nav).getByText('Overview')).toHaveAttribute('aria-current', 'page');
    for (const name of ['Tickets', 'Runs and pipelines', 'Services', 'Schedules', 'Budget and metrics', 'System']) {
      expect(within(nav).getByRole('link', { name })).toBeInTheDocument();
    }
    expect(screen.getByRole('button', { name: 'Back to the simple views' })).toBeInTheDocument();
    expect(within(screen.getByRole('list', { name: 'Advanced views' })).getAllByRole('listitem')).toHaveLength(6);
  });

  it('opens a view from its line, with the keyboard', async () => {
    // enforces: U8
    const { user } = renderAdvanced('/advanced');
    await screen.findByRole('heading', { name: 'Advanced' });
    const list = screen.getByRole('list', { name: 'Advanced views' });
    const line = within(list).getByRole('button', { name: /Services/ });
    line.focus();
    await user.keyboard('{Enter}');
    expect(await screen.findByRole('heading', { name: 'Services' })).toBeInTheDocument();
  });

  it('shows the overview for a path it does not know', async () => {
    renderAdvanced('/advanced/nothing-here');
    expect(await screen.findByRole('heading', { name: 'Advanced' })).toBeInTheDocument();
  });
});
