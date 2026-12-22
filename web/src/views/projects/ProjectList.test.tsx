// The project list: every project on a ruled line, the empty state and the error state each with their button.
// enforces: U4 (empty and error states have their button), U3 (plain words), A26 (a sentence, not colour alone)
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderApp } from '../../test/render.tsx';
import { routes } from './index.tsx';

describe('the project list', () => {
  it('lists each project with what is open and whether anything checks changes', async () => {
    renderApp({ at: '/projects', routes });
    const list = await screen.findByRole('list', { name: 'Your projects' });
    const items = within(list).getAllByRole('listitem');
    expect(items).toHaveLength(3);
    expect(within(list).getByRole('button', { name: /^docs/ })).toHaveTextContent('Nothing checks changes yet');
    expect(within(list).getByRole('button', { name: /^my-site/ })).toHaveTextContent('Changes are checked');
    expect(screen.getByRole('button', { name: 'Add a project' })).toBeInTheDocument();
  });

  it('opens a project from the keyboard', async () => {
    const { user } = renderApp({ at: '/projects', routes });
    const list = await screen.findByRole('list', { name: 'Your projects' });
    const first = within(list).getByRole('button', { name: /^docs/ });
    first.focus();
    await user.keyboard('{Enter}');
    expect(await screen.findByRole('heading', { level: 1, name: 'docs' })).toBeInTheDocument();
  });

  it('says what to do first when there are no projects, with one button', async () => {
    const { user } = renderApp({ at: '/projects', scenario: 'empty', routes });
    expect(await screen.findByText('You have no projects yet. Add one to start asking for changes.')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Add a project' })).toHaveLength(1);
    await user.click(screen.getByRole('button', { name: 'Add a project' }));
    expect(await screen.findByText('How do you want to add it?')).toBeInTheDocument();
  });

  it('says what happened and offers the fix when the list cannot be read', async () => {
    renderApp({ at: '/projects', scenario: 'error:server_error', routes });
    const alerts = await screen.findAllByRole('alert');
    expect(alerts.some((a) => within(a).queryByText('Something went wrong inside mandalia.') !== null)).toBe(true);
    expect(screen.getAllByRole('button', { name: 'Try again' }).length).toBeGreaterThan(0);
  });

});
