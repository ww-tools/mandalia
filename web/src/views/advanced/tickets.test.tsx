// Tickets: the list, and one ticket as one ordered trace with logs, evidence, criteria results and the diff.
// enforces: U4, U8
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { handlerGroups } from '../../api/mock/handlers/registry.ts';
import { route } from '../../api/mock/handlers/types.ts';
import { renderApp, renderWithApi } from '../../test/render.tsx';
import { routes } from './index.tsx';
import { renderAdvanced } from './testing.tsx';
import { LogPanel } from './LogPanel.tsx';
import { buildTrace } from './Tickets.tsx';

describe('the ticket list', () => {
  it('shows every ticket with its project and stage, and opens one', async () => {
    const { user } = renderAdvanced('/advanced/tickets');
    const list = await screen.findByRole('list', { name: 'Tickets' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(18);
    expect(screen.getByText('18 tickets.')).toBeInTheDocument();
    await user.click(within(list).getByRole('button', { name: /SHOP-12: Faster tests/ }));
    expect(await screen.findByRole('heading', { name: 'SHOP-12: Faster tests' })).toBeInTheDocument();
  });

  it('says what to do first when there are none, with one button', async () => {
    // enforces: U4
    renderAdvanced('/advanced/tickets', { scenario: 'empty' });
    expect(await screen.findByText(/There are no tickets yet/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Ask for something' })).toBeInTheDocument();
  });

  it('says what happened and offers the fix when the kernel fails, and the fix reads again', async () => {
    // enforces: U4
    const { user } = renderAdvanced('/advanced/tickets', {
      prepare: (k) => {
        k.failNext('GET', '/tickets', 'server_error', 500);
      },
    });
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('heading')).toBeInTheDocument();
    await user.click(within(alert).getByRole('button'));
    expect(await screen.findByRole('list', { name: 'Tickets' })).toBeInTheDocument();
  });
});

describe('one ticket', () => {
  it('leads with the facts and puts the trace in time order, oldest first', async () => {
    renderAdvanced('/advanced/tickets/SHOP-12');
    const trace = await screen.findByRole('list', { name: 'Trace' });
    const items = within(trace).getAllByRole('listitem').map((li) => li.textContent ?? '');
    expect(items[0]).toContain('You asked for this.');
    expect(items.some((x) => x.includes('Attempt 1 by the Builder'))).toBe(true);
    expect(items[items.length - 1]).toContain('You approved it.');
    expect(screen.getByText('One attempt in all.')).toBeInTheDocument();
    expect(screen.getByText('Published as')).toBeInTheDocument();
    expect(screen.getByText('a1b2c3d')).toBeInTheDocument();
  });

  it('shows each attempt with its outcome in words and its cost', async () => {
    renderAdvanced('/advanced/tickets/DOCS-9');
    const trace = await screen.findByRole('list', { name: 'Trace' });
    const attempts = within(trace).getAllByRole('listitem').filter((li) => (li.textContent ?? '').includes('Attempt'));
    expect(attempts).toHaveLength(3);
    for (const a of attempts) {
      expect(within(a).getByText('Failed')).toBeInTheDocument();
      expect(a.textContent).toMatch(/Cost \$|Cost .*\d/);
    }
  });

  it('shows the criteria results with their evidence', async () => {
    renderAdvanced('/advanced/tickets/SHOP-12');
    const list = await screen.findByRole('list', { name: 'Criteria results' });
    expect(within(list).getAllByText('Passed')).toHaveLength(2);
    expect(within(list).getByText('Evidence: 212 passed, 0 failed')).toBeInTheDocument();
    expect(within(list).getByText('No evidence was recorded.')).toBeInTheDocument();
    expect(within(list).getByText('Check: npm test')).toBeInTheDocument();
  });

  it('shows a criterion that has not run, in words', async () => {
    renderAdvanced('/advanced/tickets/SITE-27');
    const list = await screen.findByRole('list', { name: 'Criteria results' });
    expect(within(list).getAllByText('Not run')).toHaveLength(2);
  });

  it('shows the change as files, and opens one diff with the keyboard', async () => {
    const { user } = renderAdvanced('/advanced/tickets/SHOP-12');
    expect(await screen.findByText('2 files changed.')).toBeInTheDocument();
    expect(screen.getByText('8 added, 20 removed')).toBeInTheDocument();
    const summary = screen.getByText('Show the diff of package.json');
    summary.focus();
    await user.keyboard('{Enter}');
    expect(await screen.findByLabelText('Diff of package.json')).toHaveTextContent('the new line of package.json');
  });

  it('says how many changed files are not shown', async () => {
    const file = { path: 'a.txt', added: 1, removed: 0, patch: '+a', cut: false };
    const answer = route('GET /tickets/{id}/diff', () => ({ ticket: 'SHOP-12', commit: null, files: [file], left_out: 3 }));
    renderApp({ at: '/advanced/tickets/SHOP-12', routes, groups: [[answer], ...handlerGroups] });
    expect(await screen.findByText('3 more changed files are not shown.')).toBeInTheDocument();
  });

  it('names an attempt no worker does, and one nobody has taken, without made-up words', async () => {
    renderAdvanced('/advanced/tickets/SHOP-12', {
      prepare: (k) => {
        const t = k.state.tickets.find((x) => x.id === 'SHOP-12');
        t?.attempts.forEach((a) => {
          a.role = null;
          a.started_at = null;
        });
      },
    });
    const trace = await screen.findByRole('list', { name: 'Trace' });
    const last = within(trace).getAllByRole('listitem').at(-1);
    expect(last).toHaveTextContent('Attempt 1');
    expect(last).toHaveTextContent('Not yet');
    expect(last).not.toHaveTextContent('by the');
  });

  it('says there is no change yet for a ticket nobody has worked on', async () => {
    renderAdvanced('/advanced/tickets/SITE-31');
    expect(await screen.findByText('This ticket has no change yet.')).toBeInTheDocument();
  });

  it('shows the log of an attempt when asked, and hides it again', async () => {
    const { user } = renderAdvanced('/advanced/tickets/SHOP-12');
    const open = await screen.findByRole('button', { name: 'Show the log of attempt 1' });
    expect(open).toHaveAttribute('aria-expanded', 'false');
    await user.click(open);
    expect(await screen.findByLabelText('Log of attempt 1', { selector: 'pre' })).toHaveTextContent('212 passed, 0 failed');
    expect(screen.getByText('The attempt has ended. This is the whole log.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Hide the log of attempt 1' }));
    expect(screen.queryByLabelText('Log of attempt 1', { selector: 'pre' })).not.toBeInTheDocument();
  });

  it('shows an error with a fix button for a ticket that is not there', async () => {
    // enforces: U4
    renderAdvanced('/advanced/tickets/NOPE-1');
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('heading')).toBeInTheDocument();
    expect(within(alert).getByRole('button')).toBeInTheDocument();
  });

  it('keeps the page and shows an error in the diff alone when only the diff fails', async () => {
    // enforces: U4
    const { kernel } = renderAdvanced('/advanced/tickets/SHOP-12');
    kernel.failNext('GET', '/tickets/SHOP-12/diff', 'server_error', 500);
    expect(await screen.findByRole('list', { name: 'Trace' })).toBeInTheDocument();
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
  });
});

describe('the trace', () => {
  it('puts an attempt among the timeline at the time it started', () => {
    const at = (m: number): string => new Date(Date.UTC(2026, 11, 21, 12, m)).toISOString();
    const trace = buildTrace({
      timeline: [
        { seq: 1, at: at(0), actor: { kind: 'you' }, sentence: 'asked', step: null, attempt: null },
        { seq: 2, at: at(10), actor: { kind: 'mandalia' }, sentence: 'finished', step: null, attempt: null },
      ],
      attempts: [{ id: 'A1', ticket: 'T', run: 'R', step: 'S', number: 1, role: 'Builder', state: 'succeeded', started_at: at(5), ended_at: at(9), cost: { amount: 1, currency: 'USD' }, summary: 's' }],
    });
    expect(trace.map((x) => x.kind)).toEqual(['timeline', 'attempt', 'timeline']);
  });
});

describe('the live tail of a log', () => {
  it('adds what is new while the attempt runs, and stops when it ends', async () => {
    const { user } = renderWithApi(<LogPanel attempt="SITE-27-A1" number={1} pollMs={20} />);
    const log = await screen.findByRole('log');
    expect(log).toHaveTextContent('$ npm test');
    await waitFor(() => {
      expect(screen.getByRole('log')).toHaveTextContent('checks started');
    });
    expect(screen.getByRole('log')).toHaveTextContent('running 212 tests');
    expect(await screen.findByText('The attempt has ended. This is the whole log.')).toBeInTheDocument();
    expect(user).toBeDefined();
  });

  it('can be held still and started again', async () => {
    const { user, kernel } = renderWithApi(<LogPanel attempt="SITE-27-A1" number={1} pollMs={60} />);
    await screen.findByRole('log');
    await user.click(await screen.findByRole('button', { name: 'Stop following' }));
    expect(screen.getByText('Not following. The log may have grown.')).toBeInTheDocument();
    const reads = kernel.calls.filter((c) => c.path.startsWith('/attempts/SITE-27-A1/log')).length;
    await new Promise((r) => setTimeout(r, 200));
    expect(kernel.calls.filter((c) => c.path.startsWith('/attempts/SITE-27-A1/log')).length).toBe(reads);
    await user.click(screen.getByRole('button', { name: 'Follow' }));
    await waitFor(() => {
      expect(screen.getByRole('log')).toHaveTextContent('checks started');
    });
  });

  it('shows an error with a fix when the log cannot be read', async () => {
    // enforces: U4
    const { kernel } = renderWithApi(<LogPanel attempt="SITE-27-A1" number={1} pollMs={20} />);
    kernel.failNext('GET', '/attempts/SITE-27-A1/log', 'server_error', 500, 'no', 5);
    expect(await screen.findByRole('alert')).toBeInTheDocument();
  });
});
