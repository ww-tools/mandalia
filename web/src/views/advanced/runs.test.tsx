// Runs and pipelines: the list, one run with its steps and artifacts, and an approval step's buttons.
// enforces: U4, U5, U8
import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderAdvanced } from './testing.tsx';
import { held } from '../../test/failing.ts';

describe('the run list', () => {
  it('shows every run with its state in words and opens one', async () => {
    const { user } = renderAdvanced('/advanced/runs');
    const list = await screen.findByRole('list', { name: 'Runs and pipelines' });
    expect(within(list).getAllByRole('listitem').length).toBeGreaterThan(10);
    expect(within(list).getByText('Waiting for you')).toBeInTheDocument();
    expect(within(list).getAllByText('Succeeded').length).toBeGreaterThan(1);
    expect(within(list).getAllByText('Failed')).toHaveLength(1);
    await user.click(within(list).getByRole('button', { name: /RUN-401: nightly-backup/ }));
    expect(await screen.findByRole('heading', { name: 'RUN-401: nightly-backup' })).toBeInTheDocument();
  });

  it('says what to do first when nothing has run, with one button', async () => {
    // enforces: U4
    renderAdvanced('/advanced/runs', { scenario: 'empty' });
    expect(await screen.findByText(/Nothing has run yet/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Ask for something' })).toBeInTheDocument();
  });

  it('shows an error with its fix button, and the fix reads again', async () => {
    // enforces: U4
    const { user } = renderAdvanced('/advanced/runs', {
      prepare: (k) => {
        k.failNext('GET', '/runs', 'server_error', 500);
      },
    });
    const alert = await screen.findByRole('alert');
    await user.click(within(alert).getByRole('button'));
    expect(await screen.findByRole('list', { name: 'Runs and pipelines' })).toBeInTheDocument();
  });
});

describe('one run', () => {
  it('shows its steps in order with what each needs', async () => {
    renderAdvanced('/advanced/runs/RUN-SHOP-12');
    const steps = await screen.findByRole('list', { name: 'Steps' });
    const items = within(steps).getAllByRole('listitem');
    expect(items.map((li) => within(li).getAllByText(/./)[0]?.textContent)).toEqual(['implement', 'check', 'review', 'approve', 'publish']);
    expect(items[1]).toHaveTextContent('Needs implement');
    expect(items[0]).toHaveTextContent('Needs nothing');
    expect(items[0]).toHaveTextContent('Attempts: 1.');
    expect(within(steps).getAllByText('Succeeded')).toHaveLength(5);
  });

  it('shows its artifacts', async () => {
    renderAdvanced('/advanced/runs/RUN-SHOP-12');
    const list = await screen.findByRole('list', { name: 'Artifacts' });
    expect(within(list).getByText('test-report.txt')).toBeInTheDocument();
    expect(within(list).getAllByRole('listitem')).toHaveLength(2);
  });

  it('shows a kept file as text when asked, and hides it again', async () => {
    const { user } = renderAdvanced('/advanced/runs/RUN-SHOP-12');
    await user.click(await screen.findByRole('button', { name: 'Show test-report.txt' }));
    expect(await screen.findByLabelText('Contents of test-report.txt')).toHaveTextContent('All tests passed.');
    await user.click(screen.getByRole('button', { name: 'Hide test-report.txt' }));
    expect(screen.queryByLabelText('Contents of test-report.txt')).not.toBeInTheDocument();
  });

  it('says what happened when a kept file cannot be read', async () => {
    const { user, kernel } = renderAdvanced('/advanced/runs/RUN-SHOP-12');
    const show = await screen.findByRole('button', { name: 'Show test-report.txt' });
    kernel.failNext('GET', /^\/blobs\//, 'not_found', 404);
    await user.click(show);
    expect(await screen.findByRole('alert')).toBeInTheDocument();
  });

  it('says when a run has no artifacts', async () => {
    renderAdvanced('/advanced/runs/RUN-401');
    expect(await screen.findByText('This run has made no artifacts.')).toBeInTheDocument();
  });

  it('shows an approval step with its buttons, the recommended one marked, and approves it', async () => {
    // enforces: U5
    const { user, kernel } = renderAdvanced('/advanced/runs/RUN-SITE-26');
    const group = await screen.findByRole('group', { name: 'Decide this step' });
    const approve = within(group).getByRole('button', { name: /Approve/ });
    expect(group).toHaveTextContent('Recommended');
    expect(within(group).getByRole('button', { name: /Ask for changes/ })).toBeInTheDocument();
    expect(within(group).getByRole('button', { name: /Show the change/ })).toBeInTheDocument();
    await user.click(approve);
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.method === 'POST' && c.path === '/approvals/SITE-26-approve/decide')).toBe(true);
    });
    await waitFor(() => {
      expect(screen.queryByRole('group', { name: 'Decide this step' })).not.toBeInTheDocument();
    });
  });

  it('asks for changes with a note, in a box that closes with Escape', async () => {
    const { user, kernel } = renderAdvanced('/advanced/runs/RUN-SITE-26');
    const group = await screen.findByRole('group', { name: 'Decide this step' });
    await user.click(within(group).getByRole('button', { name: /Ask for changes/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Ask for changes' });
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    await user.click(within(group).getByRole('button', { name: /Ask for changes/ }));
    await user.type(await screen.findByLabelText('What should change?'), 'Use the darker green');
    await user.click(screen.getByRole('button', { name: 'Send it back' }));
    await waitFor(() => {
      const call = kernel.calls.find((c) => c.path === '/approvals/SITE-26-approve/decide');
      expect(call?.body).toEqual({ approved: false, note: 'Use the darker green' });
    });
    expect(dialog).toBeDefined();
  });

  it('shows an error with a fix button when the decision fails, and keeps the buttons', async () => {
    // enforces: U4
    const { user, kernel } = renderAdvanced('/advanced/runs/RUN-SITE-26');
    const group = await screen.findByRole('group', { name: 'Decide this step' });
    kernel.failNext('POST', '/approvals/SITE-26-approve/decide', 'server_error', 500);
    await user.click(within(group).getByRole('button', { name: /Approve/ }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Decide this step' })).toBeInTheDocument();
  });

  it('U6 does not open the note while an approval is on its way', async () => {
    const { user, client } = renderAdvanced('/advanced/runs/RUN-SITE-26');
    const group = await screen.findByRole('group', { name: 'Decide this step' });
    const approval = held(client, 'POST /approvals/{step}/decide');
    await user.click(within(group).getByRole('button', { name: /Approve/ }));
    await user.click(within(group).getByRole('button', { name: /Ask for changes/ }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    act(() => {
      approval.fail();
    });
    expect(await screen.findByRole('alert')).toBeInTheDocument();
  });

  it('shows an error for a run that is not there, with a button', async () => {
    // enforces: U4
    renderAdvanced('/advanced/runs/RUN-NOPE');
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
  });

  it('says a run with no steps has none yet', async () => {
    const { user } = renderAdvanced('/advanced/schedules');
    await user.click(await screen.findByRole('button', { name: 'Run nightly-backup now' }));
    const link = within(await screen.findByRole('status')).getByRole('link');
    await user.click(link);
    expect(await screen.findByText('This run has no steps yet.')).toBeInTheDocument();
  });
});
