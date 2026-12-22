// System: heartbeat and tick phases, problems (clear, replay), workers, version and upgrade state, the doctor.
// enforces: U4, U8
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderAdvanced } from './testing.tsx';

describe('the heartbeat', () => {
  it('shows the last tick, the interval and each tick phase with its state in words', async () => {
    renderAdvanced('/advanced/system');
    const phases = await screen.findByRole('list', { name: 'Tick phases' });
    expect(within(phases).getAllByRole('listitem')).toHaveLength(4);
    expect(within(phases).getAllByText('On time')).toHaveLength(3);
    expect(within(phases).getByText('Slow')).toBeInTheDocument();
    expect(within(phases).getByText('Last run took 380 ms')).toBeInTheDocument();
    expect(screen.getByText('5 seconds')).toBeInTheDocument();
  });

  it('shows an error in its own part, and the other parts still show', async () => {
    // enforces: U4
    renderAdvanced('/advanced/system', { prepare: (k) => { k.failNext('GET', '/heartbeat', 'server_error', 500); } });
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
    expect(await screen.findByRole('list', { name: 'Workers' })).toBeInTheDocument();
  });
});

describe('problems', () => {
  it('lists open and cleared problems with their causes', async () => {
    renderAdvanced('/advanced/system');
    const list = await screen.findByRole('list', { name: 'Problems' });
    const [open, cleared] = within(list).getAllByRole('listitem');
    expect(screen.getByText('One problem is open.')).toBeInTheDocument();
    expect(open).toHaveTextContent('The worker lost its connection');
    expect(open).toHaveTextContent('Open');
    expect(cleared).toHaveTextContent('Cleared by mandalia');
    expect(cleared).toHaveTextContent('Setting: limits.max_parallel');
    expect(within(cleared as HTMLElement).queryByRole('button', { name: /Clear problem/ })).not.toBeInTheDocument();
  });

  it('clears an open problem', async () => {
    const { user, kernel } = renderAdvanced('/advanced/system');
    await screen.findByRole('list', { name: 'Problems' });
    await user.click(screen.getByRole('button', { name: 'Clear problem INC-1' }));
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.method === 'POST' && c.path === '/incidents/INC-1/clear')).toBe(true);
    });
    expect(await screen.findByText('Cleared by you')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Clear problem INC-1' })).not.toBeInTheDocument();
  });

  it('shows the replay of a problem, and hides it again', async () => {
    const { user } = renderAdvanced('/advanced/system');
    await screen.findByRole('list', { name: 'Problems' });
    const open = screen.getByRole('button', { name: 'Show the replay of problem INC-1' });
    open.focus();
    await user.keyboard('{Enter}');
    const replay = await screen.findByRole('list', { name: 'Replay of problem INC-1' });
    expect(within(replay).getAllByRole('listitem')).toHaveLength(3);
    expect(replay).toHaveTextContent('The worker stopped sending its heartbeat.');
    await user.click(screen.getByRole('button', { name: 'Hide the replay of problem INC-1' }));
    expect(screen.queryByRole('list', { name: 'Replay of problem INC-1' })).not.toBeInTheDocument();
  });

  it('shows an error with a fix when clearing fails, and keeps the problem open', async () => {
    // enforces: U4
    const { user, kernel } = renderAdvanced('/advanced/system');
    await screen.findByRole('list', { name: 'Problems' });
    kernel.failNext('POST', '/incidents/INC-1/clear', 'server_error', 500);
    await user.click(screen.getByRole('button', { name: 'Clear problem INC-1' }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Clear problem INC-1' })).toBeInTheDocument();
  });

  it('says there are none when there are none', async () => {
    // enforces: U4
    renderAdvanced('/advanced/system', { scenario: 'empty' });
    expect(await screen.findByText('There are no problems. Nothing needs clearing.')).toBeInTheDocument();
  });
});

describe('workers', () => {
  it('lists workers with state, capacity and labels', async () => {
    renderAdvanced('/advanced/system');
    const list = await screen.findByRole('list', { name: 'Workers' });
    const [mine, spare] = within(list).getAllByRole('listitem');
    expect(mine).toHaveTextContent('This computer, built in');
    expect(mine).toHaveTextContent('Busy');
    expect(mine).toHaveTextContent('Using 1 of 2');
    expect(mine).toHaveTextContent('Labels: linux, docker');
    expect(spare).toHaveTextContent('Offline');
  });

  it('makes a worker token that is shown once', async () => {
    const { user } = renderAdvanced('/advanced/system');
    await screen.findByRole('list', { name: 'Workers' });
    expect(screen.queryByText('mock-token-shown-once')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Make a worker token' }));
    const status = await screen.findByText('This token is shown once. Copy it now.');
    expect(status).toBeInTheDocument();
    expect(screen.getByText('mock-token-shown-once')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'I have copied it' }));
    expect(screen.queryByText('mock-token-shown-once')).not.toBeInTheDocument();
  });

  it('shows an error with a fix button when the workers cannot be read', async () => {
    // enforces: U4
    renderAdvanced('/advanced/system', { prepare: (k) => { k.failNext('GET', '/runners', 'server_error', 500); } });
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
  });
});

describe('version and upgrade', () => {
  it('shows the version, the digest and where the upgrade stands', async () => {
    const { kernel } = renderAdvanced('/advanced/system');
    kernel.state.upgrade = { state: 'refused', reason: 'The folder is not an upgrade.' };
    expect(await screen.findByText('Version')).toBeInTheDocument();
    expect(screen.getByText('Engine digest')).toBeInTheDocument();
    expect(await screen.findByText(/Version 0\.4\.0 is ready\. It waits for your approval\./)).toBeInTheDocument();
  });
});

describe('the doctor', () => {
  it('lists the checks and offers Repair only where one exists, saying what it changes', async () => {
    renderAdvanced('/advanced/system');
    const list = await screen.findByRole('list', { name: 'The doctor' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(3);
    expect(within(list).getAllByText('Fine')).toHaveLength(2);
    expect(within(list).getByText('Needs a look')).toBeInTheDocument();
    expect(within(list).getByText('Removes the three workspaces. The attempts keep their logs.')).toBeInTheDocument();
    expect(within(list).getAllByRole('button')).toHaveLength(1);
  });

  it('repairs a check and reads the report again', async () => {
    const { user, kernel } = renderAdvanced('/advanced/system');
    await screen.findByRole('list', { name: 'The doctor' });
    await user.click(screen.getByRole('button', { name: 'Repair: No old workspaces are left behind' }));
    await waitFor(() => {
      expect(kernel.calls.some((c) => c.method === 'POST' && c.path === '/doctor/stale-workspaces/repair')).toBe(true);
    });
    await waitFor(() => {
      expect(screen.getAllByText('Fine')).toHaveLength(3);
    });
    expect(screen.queryByRole('button', { name: /Repair:/ })).not.toBeInTheDocument();
  });

  it('shows an error with a fix button when the repair fails, and keeps the button', async () => {
    // enforces: U4
    const { user, kernel } = renderAdvanced('/advanced/system');
    await screen.findByRole('list', { name: 'The doctor' });
    kernel.state.ext.set('advanced.repairFails', true);
    await user.click(screen.getByRole('button', { name: 'Repair: No old workspaces are left behind' }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Repair: No old workspaces are left behind' })).toBeInTheDocument();
  });

  it('shows an error with a fix button when the doctor cannot be read', async () => {
    // enforces: U4
    renderAdvanced('/advanced/system', { prepare: (k) => { k.failNext('GET', '/doctor', 'server_error', 500); } });
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
  });
});
