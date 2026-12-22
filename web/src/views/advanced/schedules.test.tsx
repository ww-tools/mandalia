// Schedules: next and last firing, switch on and off, run now.
// enforces: U4, U8
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderAdvanced } from './testing.tsx';

describe('the schedule list', () => {
  it('shows when each schedule fires next and last fired, and its rules in words', async () => {
    renderAdvanced('/advanced/schedules');
    const list = await screen.findByRole('list', { name: 'Schedules' });
    const [night, week] = within(list).getAllByRole('listitem');
    expect(night).toHaveTextContent('nightly-backup: Every night at 3');
    expect(night).toHaveTextContent('Next firing:');
    expect(night).toHaveTextContent('Last firing:');
    expect(within(night as HTMLElement).getByRole('link', { name: 'RUN-401' })).toBeInTheDocument();
    expect(night).toHaveTextContent('skip this firing');
    expect(night).toHaveTextContent('catch up once');
    expect(week).toHaveTextContent('No next firing is planned.');
    expect(week).toHaveTextContent('It has not fired yet.');
    expect(week).toHaveTextContent('Off');
  });

  it('switches a schedule off and on again', async () => {
    const { user, kernel } = renderAdvanced('/advanced/schedules');
    await screen.findByRole('list', { name: 'Schedules' });
    await user.click(screen.getByRole('button', { name: 'Switch off nightly-backup' }));
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.path === '/schedules/sch-night/disable')).toBe(true);
    });
    await user.click(await screen.findByRole('button', { name: 'Switch on nightly-backup' }));
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.path === '/schedules/sch-night/enable')).toBe(true);
    });
    expect(await screen.findByRole('button', { name: 'Switch off nightly-backup' })).toBeInTheDocument();
  });

  it('runs a schedule now and links to the run it started', async () => {
    const { user } = renderAdvanced('/advanced/schedules');
    await screen.findByRole('list', { name: 'Schedules' });
    const run = screen.getByRole('button', { name: 'Run weekly-link-check now' });
    run.focus();
    await user.keyboard('{Enter}');
    const status = await screen.findByRole('status');
    expect(within(status).getByRole('link', { name: /RUN-5/ })).toBeInTheDocument();
  });

  it('shows an error with a fix button when a schedule cannot be run', async () => {
    // enforces: U4
    const { user, kernel } = renderAdvanced('/advanced/schedules');
    await screen.findByRole('list', { name: 'Schedules' });
    kernel.failNext('POST', '/schedules/sch-night/run', 'server_error', 500);
    await user.click(screen.getByRole('button', { name: 'Run nightly-backup now' }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
  });

  it('says what to do first when there are none, with one button', async () => {
    // enforces: U4
    renderAdvanced('/advanced/schedules', { scenario: 'empty' });
    expect(await screen.findByText(/No schedules are set/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open the projects' })).toBeInTheDocument();
  });

  it('shows an error with its fix button when the list cannot be read', async () => {
    // enforces: U4
    renderAdvanced('/advanced/schedules', { scenario: 'error:kernel_unreachable' });
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
  });
});

describe('"Try again" on a schedule', () => {
  it('U4 does the failed change again instead of only putting the error away', async () => {
    const { user, kernel } = renderAdvanced('/advanced/schedules', {
      prepare: (k) => {
        k.failNext('POST', '/schedules/sch-night/run', 'server_error', 500);
      },
    });
    await user.click(await screen.findByRole('button', { name: 'Run nightly-backup now' }));
    await user.click(within(await screen.findByRole('alert')).getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('status')).toBeInTheDocument();
    expect(kernel.calls.filter((c) => c.path === '/schedules/sch-night/run')).toHaveLength(2);
  });
});
