// Budget and metrics: the numbers, the usage windows, the numbers by role, brief version and effort, and how often each
// file is opened.
// enforces: U4, U8
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderAdvanced } from './testing.tsx';
import { percent } from './Budget.tsx';

describe('the budget view', () => {
  it('shows the seven numbers', async () => {
    renderAdvanced('/advanced/budget');
    expect(await screen.findByText('First-pass rate', { selector: 'dt' })).toBeInTheDocument();
    const facts = screen.getAllByRole('term').map((t) => t.textContent);
    expect(facts).toEqual(['First-pass rate', 'Tries that failed', 'Attempts per request', 'Cost per finished request', 'Queue age', 'Flake rate', 'Self-work share']);
    const values = screen.getAllByRole('definition').map((d) => d.textContent);
    expect(values[0]).toBe('74 percent');
    expect(values[1]).toBe('13 percent');
    expect(values[2]).toBe('1.6 times');
    expect(values[4]).toBe('23 minutes');
    expect(values[5]).toBe('2 percent');
    expect(values[6]).toBe('12 percent');
  });

  it('shows a usage window as a meter with the words, and where new steps are held', async () => {
    renderAdvanced('/advanced/budget');
    const meter = await screen.findByRole('meter', { name: 'AI provider, this week' });
    expect(meter).toHaveAttribute('aria-valuenow', '62');
    expect(screen.getByText('62 percent used')).toBeInTheDocument();
    expect(screen.getByText('New agent steps are held at 80 percent.')).toBeInTheDocument();
  });

  it('shows the numbers by brief version and by effort in tables with headings', async () => {
    renderAdvanced('/advanced/budget');
    const brief = await screen.findByRole('table', { name: 'By brief version' });
    expect(within(brief).getAllByRole('row')).toHaveLength(3);
    expect(within(brief).getByRole('rowheader', { name: 'Builder 3f2a9c01b7de' })).toBeInTheDocument();
    expect(within(brief).getByRole('columnheader', { name: 'Finished requests' })).toBeInTheDocument();
    const effort = screen.getByRole('table', { name: 'By effort' });
    expect(within(effort).getByRole('rowheader', { name: 'large' })).toBeInTheDocument();
    expect(within(effort).getAllByRole('row')).toHaveLength(4);
    expect(screen.getByRole('table', { name: 'By role' })).toBeInTheDocument();
    expect(within(effort).getByText(/^At least /)).toBeInTheDocument();
    const files = screen.getByRole('table', { name: 'Files given to agents' });
    const [used, unused] = within(files).getAllByRole('row').slice(1).map((r) => within(r).getAllByRole('cell').map((c) => c.textContent));
    expect(used).toEqual(['Builder', '24', '22', '']);
    expect(unused).toEqual(['Builder', '24', '0', 'Never opened']);
  });

  it('says what to do first when there are no numbers yet, with one button', async () => {
    // enforces: U4
    renderAdvanced('/advanced/budget', { scenario: 'empty' });
    expect(await screen.findByText(/There are no numbers yet/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Ask for something' })).toBeInTheDocument();
  });

  it('shows an error with its fix button', async () => {
    // enforces: U4
    renderAdvanced('/advanced/budget', { scenario: 'error:server_error' });
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
  });

  it('turns a rate into whole percent', () => {
    expect(percent(0.746)).toBe(75);
    expect(percent(0)).toBe(0);
  });
});
