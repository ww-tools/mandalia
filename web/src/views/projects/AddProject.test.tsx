// Add a project: four ways in, the folder a new project gets, the setup proposal in plain words, and every error.
// enforces: U1 (no terminal: add the example project with buttons only), U2, U3 (plain words), U4 (each error has its button),
// U5 (a question is buttons), A18 (the wizard says which folder a new project gets), spec 11-app 4.2
import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderApp } from '../../test/render.tsx';
import type { AppHarness as Harness } from '../../test/render.tsx';
import { handlerGroups } from '../../api/mock/handlers/registry.ts';
import { route } from '../../api/mock/handlers/types.ts';
import { routes } from './index.tsx';
import { held } from '../../test/failing.ts';
import { must } from './must.test-helper.ts';

async function openWizard(scenario: 'default' | 'empty' | 'onboardFails' = 'default'): Promise<Harness> {
  const h = renderApp({ at: '/projects/add', scenario, routes });
  await screen.findByText('How do you want to add it?');
  return h;
}

async function chooseFolder(h: Harness, ...names: string[]): Promise<void> {
  await h.user.click(screen.getByRole('button', { name: 'Choose a folder on this computer' }));
  for (const name of names) await h.user.click(await screen.findByRole('button', { name: `Open ${name}` }));
  await h.user.click(await screen.findByRole('button', { name: 'Use this folder' }));
}

describe('the first choice', () => {
  it('offers the four ways in as buttons', async () => {
    await openWizard();
    const group = screen.getByRole('group', { name: 'Ways to add a project' });
    expect(within(group).getAllByRole('button').map((b) => b.textContent)).toEqual([
      'Choose a folder on this computer',
      'Pick one from your code host',
      'Paste an address',
      'Start an empty project',
    ]);
  });

  it('goes back to the first choice', async () => {
    const h = await openWizard();
    await h.user.click(screen.getByRole('button', { name: 'Paste an address' }));
    await h.user.click(screen.getByRole('button', { name: 'Back' }));
    expect(screen.getByText('How do you want to add it?')).toBeInTheDocument();
  });
});

describe('a folder on this computer', () => {
  it('adds the folder, shows the checks in plain words and files the setup when Use this is pressed', async () => {
    const h = await openWizard();
    await chooseFolder(h, 'Your folder', 'code', 'blog');
    expect(await screen.findByRole('heading', { name: 'How this project will be checked' })).toBeInTheDocument();
    const results = screen.getByRole('list', { name: 'Results of each check' });
    expect(within(results).getAllByRole('listitem').map((li) => li.textContent)).toEqual(['Tests: It ran and passed.', 'Lint: It ran and passed.', 'No type check found.']);
    expect(screen.queryByText(/Nothing checks changes/)).not.toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'Use this' }));
    expect(await screen.findByRole('heading', { name: 'The project is added.' })).toBeInTheDocument();
    expect(screen.getByText(/Its first request, Set up blog, saves how it is checked/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'See the request' })).toHaveAttribute('href', expect.stringMatching(/^#\/requests\//));
    expect(h.kernel.state.projects.some((p) => p.id === 'blog' && p.onboarding === 'accepted')).toBe(true);
  });

  it('says the one sentence when nothing checks changes, and still adds the project', async () => {
    const h = await openWizard();
    await chooseFolder(h, 'Your folder', 'code', 'empty-notes');
    expect(await screen.findByText('Nothing checks changes to this project yet, so each request will say how it will be checked.')).toBeInTheDocument();
    expect(screen.getAllByText(/^No .* found\.$/)).toHaveLength(3);
    await h.user.click(screen.getByRole('button', { name: 'Use this' }));
    expect(await screen.findByRole('heading', { name: 'The project is added.' })).toBeInTheDocument();
    expect(h.kernel.state.projects.find((p) => p.id === 'empty-notes')?.has_checks).toBe(false);
  });

  it('lets the person change the proposed checks and saves them as a request', async () => {
    const h = await openWizard();
    await chooseFolder(h, 'Your folder', 'code', 'blog');
    await h.user.click(await screen.findByRole('button', { name: 'Change the checks' }));
    expect(screen.getByRole('heading', { level: 1, name: 'Change the checks' })).toBeInTheDocument();
    const command = must(screen.getAllByLabelText('How it runs')[0], 'field');
    await h.user.clear(command);
    await h.user.type(command, 'npm run all');
    await h.user.click(screen.getByRole('button', { name: 'Save these checks' }));
    expect(await screen.findByRole('heading', { name: 'The project is added.' })).toBeInTheDocument();
    const text = h.kernel.state.manifests.get('blog')?.text ?? '';
    expect(text).toContain('id = "tests"\nstage = "full"\nrun = "npm run all"');
    expect(h.kernel.calls.some((c) => c.path === '/projects/blog/onboard/accept')).toBe(false);
  });

  it('goes back from changing the checks, and says what happened when saving them fails', async () => {
    const h = await openWizard();
    await chooseFolder(h, 'Your folder', 'code', 'blog');
    await h.user.click(await screen.findByRole('button', { name: 'Change the checks' }));
    await h.user.click(screen.getByRole('button', { name: 'Back to what was found' }));
    await h.user.click(screen.getByRole('button', { name: 'Change the checks' }));
    h.kernel.failNext('POST', '/projects/blog/manifest', 'server_error', 500);
    await h.user.click(screen.getByRole('button', { name: 'Save these checks' }));
    expect(await screen.findByText('Something went wrong inside mandalia.')).toBeInTheDocument();
  });

  it('says in plain words that a check could not be tried and which set of tools is missing', async () => {
    const h = await openWizard();
    h.kernel.state.ext.set('scenario:onboardNoImage', true);
    await chooseFolder(h, 'Your folder', 'code', 'blog');
    expect(await screen.findByText('Tests: could not be tried. It could not be run on this computer.')).toBeInTheDocument();
    expect(screen.getByText(/set of tools called node:24, which is not on this computer/)).toBeInTheDocument();
  });

  it('keeps the project when the person says not now', async () => {
    const h = await openWizard();
    await chooseFolder(h, 'Your folder', 'code', 'blog');
    await h.user.click(await screen.findByRole('button', { name: 'Not now' }));
    const list = await screen.findByRole('list', { name: 'Your projects' });
    expect(within(list).getByRole('button', { name: /^blog/ })).toHaveTextContent('Not set up yet');
  });

  it('says the folder stays where it is', async () => {
    const h = await openWizard();
    await h.user.click(screen.getByRole('button', { name: 'Choose a folder on this computer' }));
    expect(screen.getByText('Your folder stays where it is. mandalia works on its own copy of it.')).toBeInTheDocument();
  });

  it('says what happened when the folder is already a project, and lets the person choose another', async () => {
    const h = await openWizard();
    await h.user.click(screen.getByRole('button', { name: 'Choose a folder on this computer' }));
    h.kernel.state.projects.push({ ...(must(h.kernel.state.projects[0], 'project')), id: 'copy', folder: 'C:\\Users\\you\\code\\blog' });
    await h.user.click(await screen.findByRole('button', { name: 'Open Your folder' }));
    await h.user.click(await screen.findByRole('button', { name: 'Open code' }));
    await h.user.click(await screen.findByRole('button', { name: 'Open blog' }));
    await h.user.click(await screen.findByRole('button', { name: 'Use this folder' }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByText('That project is already added.')).toBeInTheDocument();
    await h.user.click(within(alert).getByRole('button', { name: 'Choose another' }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Folders on this computer' })).toBeInTheDocument();
  });

  it('says what happened when the folder is not allowed', async () => {
    const h = await openWizard();
    await h.user.click(screen.getByRole('button', { name: 'Choose a folder on this computer' }));
    h.kernel.failNext('POST', '/projects', 'folder_not_allowed', 422);
    await h.user.click(await screen.findByRole('button', { name: 'Open Your folder' }));
    await h.user.click(await screen.findByRole('button', { name: 'Use this folder' }));
    expect(await screen.findByText('mandalia cannot use that folder.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Choose another folder' })).toBeInTheDocument();
  });
});

describe('a pasted address', () => {
  it('asks for an address when there is none', async () => {
    const h = await openWizard();
    await h.user.click(screen.getByRole('button', { name: 'Paste an address' }));
    await h.user.click(screen.getByRole('button', { name: 'Add this project' }));
    expect(await screen.findByText('Paste an address first.')).toBeInTheDocument();
    expect(h.kernel.calls.some((c) => c.method === 'POST' && c.path === '/projects')).toBe(false);
  });

  it('says which folder the new project gets, then adds it with the Enter key', async () => {
    const h = await openWizard();
    await h.user.click(screen.getByRole('button', { name: 'Paste an address' }));
    await h.user.type(screen.getByLabelText('Address of the project'), 'https://example.com/you/garden.git');
    expect(screen.getByText('It gets its own folder: C:\\Users\\you\\mandalia\\garden.')).toBeInTheDocument();
    await h.user.keyboard('{Enter}');
    expect(await screen.findByRole('heading', { name: 'How this project will be checked' })).toBeInTheDocument();
    expect(h.kernel.state.projects.find((p) => p.id === 'garden')?.source).toEqual({ kind: 'address', url: 'https://example.com/you/garden.git' });
  });

  it('says what happened when the address does not answer, keeps what was typed, and tries again', async () => {
    const h = await openWizard();
    await h.user.click(screen.getByRole('button', { name: 'Paste an address' }));
    await h.user.type(screen.getByLabelText('Address of the project'), 'https://nowhere.example/x');
    await h.user.click(screen.getByRole('button', { name: 'Add this project' }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByText('That address could not be reached.')).toBeInTheDocument();
    expect(screen.getByLabelText('Address of the project')).toHaveValue('https://nowhere.example/x');
    await h.user.click(within(alert).getByRole('button', { name: 'Try again' }));
    await waitFor(() => {
      expect(h.kernel.calls.filter((c) => c.method === 'POST' && c.path === '/projects')).toHaveLength(2);
    });
  });
});

describe('an empty project from a starter', () => {
  it('names the project, says its folder and adds it', async () => {
    const h = await openWizard();
    await h.user.click(screen.getByRole('button', { name: 'Start an empty project' }));
    await h.user.click(screen.getByRole('button', { name: 'A website' }));
    const name = screen.getByLabelText('Name of the project');
    expect(name).toHaveValue('my-website');
    expect(screen.getByText('It gets its own folder: C:\\Users\\you\\mandalia\\my-website.')).toBeInTheDocument();
    await h.user.clear(name);
    await h.user.click(screen.getByRole('button', { name: 'Start this project' }));
    expect(await screen.findByText('Give the project a name first.')).toBeInTheDocument();
    await h.user.type(name, 'bakery');
    await h.user.click(screen.getByRole('button', { name: 'Start this project' }));
    expect(await screen.findByRole('heading', { name: 'How this project will be checked' })).toBeInTheDocument();
    expect(h.kernel.state.projects.find((p) => p.id === 'bakery')?.folder).toBe('C:\\Users\\you\\mandalia\\bakery');
  });

  it('says the project exists when the name is taken', async () => {
    const h = await openWizard();
    await h.user.click(screen.getByRole('button', { name: 'Start an empty project' }));
    await h.user.click(screen.getByRole('button', { name: 'A set of documents' }));
    await h.user.clear(screen.getByLabelText('Name of the project'));
    await h.user.type(screen.getByLabelText('Name of the project'), 'docs');
    await h.user.click(screen.getByRole('button', { name: 'Start this project' }));
    expect(await screen.findByText('That project is already added.')).toBeInTheDocument();
  });
});

describe('a project from the code host', () => {
  it('says what to do when no code host is connected, with one button', async () => {
    const h = await openWizard();
    await h.user.click(screen.getByRole('button', { name: 'Pick one from your code host' }));
    expect(await screen.findByText('No code host is connected yet. You can still add a project that lives on this computer.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Connect a code host' })).toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'Choose a folder instead' }));
    expect(screen.getByRole('region', { name: 'Folders on this computer' })).toBeInTheDocument();
  });

  it('lists the projects of the connected code host and adds the one picked', async () => {
    const h = await openWizard();
    const forge = h.kernel.state.setup.steps.find((s) => s.id === 'forge');
    if (forge !== undefined) forge.status = { state: 'done', summary: 'The code host is connected.' };
    await h.user.click(screen.getByRole('button', { name: 'Pick one from your code host' }));
    const list = await screen.findByRole('list', { name: 'Projects on your code host' });
    await h.user.click(within(list).getByRole('button', { name: /you\/recipes/ }));
    expect(screen.getByText('It gets its own folder: C:\\Users\\you\\mandalia\\recipes.')).toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'Add this project' }));
    expect(await screen.findByRole('heading', { name: 'How this project will be checked' })).toBeInTheDocument();
    expect(h.kernel.state.projects.find((p) => p.id === 'recipes')?.source).toEqual({ kind: 'host_repo', repo: 'you/recipes' });
  });

  it('says so when the code host has nothing to pick, and offers a folder instead', async () => {
    const h = await openWizard();
    const forge = h.kernel.state.setup.steps.find((s) => s.id === 'forge');
    if (forge !== undefined) forge.status = { state: 'done', summary: 'The code host is connected.' };
    h.kernel.state.ext.set('projects:repos', []);
    await h.user.click(screen.getByRole('button', { name: 'Pick one from your code host' }));
    expect(await screen.findByText(/Your code host has no projects to pick from/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Choose a folder instead' })).toBeInTheDocument();
  });

  it('says what happened when the list cannot be read', async () => {
    const h = await openWizard();
    const forge = h.kernel.state.setup.steps.find((s) => s.id === 'forge');
    if (forge !== undefined) forge.status = { state: 'done', summary: 'The code host is connected.' };
    h.kernel.failNext('GET', '/code-host/repos', 'server_error', 500);
    await h.user.click(screen.getByRole('button', { name: 'Pick one from your code host' }));
    expect(await screen.findByText('Something went wrong inside mandalia.')).toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('list', { name: 'Projects on your code host' })).toBeInTheDocument();
  });
});

describe('when the project cannot be read', () => {
  it('says what happened, that the project is added, and tries again', async () => {
    const h = await openWizard('onboardFails');
    await chooseFolder(h, 'Your folder', 'code', 'blog');
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByText('mandalia could not read the project.')).toBeInTheDocument();
    expect(screen.getByText('The project is added either way.')).toBeInTheDocument();
    h.kernel.state.ext.delete('scenario:onboardFails');
    await h.user.click(within(alert).getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Tests: It ran and passed.')).toBeInTheDocument();
  });

  it('says what happened when the project itself cannot be read for the proposal (broken folder)', async () => {
    const h = await openWizard();
    await chooseFolder(h, 'Your folder', 'code', 'broken-site');
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByText('mandalia could not read the project.')).toBeInTheDocument();
    expect(within(alert).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Not now' })).toBeInTheDocument();
  });

  it('says what happened when Use this fails, and offers to try again', async () => {
    const h = await openWizard();
    await chooseFolder(h, 'Your folder', 'code', 'blog');
    await screen.findByText('Tests: It ran and passed.');
    h.kernel.failNext('POST', '/projects/blog/onboard/accept', 'server_error', 500);
    await h.user.click(screen.getByRole('button', { name: 'Use this' }));
    expect(await screen.findByText('Something went wrong inside mandalia.')).toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('heading', { name: 'The project is added.' })).toBeInTheDocument();
  });

  it('shows the commands only under Details', async () => {
    const h = await openWizard();
    await chooseFolder(h, 'Your folder', 'code', 'blog');
    await screen.findByText('Tests: It ran and passed.');
    const details = screen.getByText('Details').closest('details');
    expect(details).not.toHaveAttribute('open');
    expect(details).toHaveTextContent('npm test');
  });
});

describe('an unfinished project', () => {
  it('opens at its proposal when the page is opened for it', async () => {
    const h = renderApp({ at: '/projects/add?project=docs', routes });
    expect(await screen.findByRole('heading', { name: 'How this project will be checked' })).toBeInTheDocument();
    expect(await screen.findByText('Nothing checks changes to this project yet, so each request will say how it will be checked.')).toBeInTheDocument();
    await waitFor(() => {
      expect(h.kernel.calls.some((c) => c.path === '/projects/docs/onboard')).toBe(true);
    });
  });

  it('says what happened when that project is not there', async () => {
    renderApp({ at: '/projects/add?project=nothing', routes });
    expect(await screen.findByText('That could not be found.')).toBeInTheDocument();
  });
});

describe('while the project is being read', () => {
  it('asks again until the proposal is ready', async () => {
    const h = renderApp({ at: '/projects/add?project=docs', routes });
    h.kernel.state.ext.set('scenario:onboardReading', true);
    expect(await screen.findByText(/is reading the project/)).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: 'Use this' }, { timeout: 5000 })).toBeInTheDocument();
  }, 10000);

  it('says what happened when asking again fails, and a retry is not stuck on the old error', async () => {
    const h = renderApp({ at: '/projects/add?project=docs', routes });
    h.kernel.state.ext.set('scenario:onboardReading', true);
    h.kernel.failNext('GET', '/projects/docs/onboard', 'server_error', 500);
    expect(await screen.findByText('Something went wrong inside mandalia.', undefined, { timeout: 5000 })).toBeInTheDocument();
    h.kernel.state.ext.set('scenario:onboardReading', false);
    await h.user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('button', { name: 'Use this' })).toBeInTheDocument();
  }, 10000);
});

// Added by the review of this piece.
describe('the proposal, at the edges', () => {
  const atDocs = (): Harness => renderApp({ at: '/projects/add?project=docs', routes });

  it('moves focus to the heading when the checks are opened for changing and again on the way back', async () => {
    const h = atDocs();
    await h.user.click(await screen.findByRole('button', { name: 'Change the checks' }));
    expect(screen.getByRole('heading', { level: 1, name: 'Change the checks' })).toHaveFocus();
    await h.user.click(screen.getByRole('button', { name: 'Back to what was found' }));
    expect(screen.getByRole('heading', { level: 1, name: 'How this project will be checked' })).toHaveFocus();
  });

  it('keeps the keyboard in the list after a check is removed', async () => {
    const h = atDocs();
    await h.user.click(await screen.findByRole('button', { name: 'Change the checks' }));
    await h.user.click(screen.getByRole('button', { name: 'Add a check' }));
    await h.user.click(screen.getByRole('button', { name: 'Remove New check' }));
    expect(screen.getByRole('button', { name: 'Add a check' })).toHaveFocus();
  });

  it('can be left while the project is still being read, and says when pausing holds it', async () => {
    const h = renderApp({ at: '/projects/add?project=docs', groups: [[route('POST /projects/{id}/onboard', () => ({ state: 'reading' as const, project: 'docs' })), route('GET /projects/{id}/onboard', () => ({ state: 'reading' as const, project: 'docs' }))], ...handlerGroups], routes });
    await screen.findByText(/is reading the project/);
    expect(screen.getByRole('button', { name: 'Do this later' })).toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'Pause all work' }));
    expect(await screen.findByText(/the reading is waiting/)).toBeInTheDocument();
  });
});

describe('a reload, a second window and a second press', () => {
  const onboardPosts = (h: Harness): number => h.kernel.calls.filter((c) => c.method === 'POST' && c.path === '/projects/docs/onboard').length;

  it('keeps the new project in the address, so a reload comes back to its proposal', async () => {
    const h = await openWizard();
    await chooseFolder(h, 'Your folder', 'code', 'blog');
    await screen.findByRole('button', { name: 'Use this' });
    expect(h.at()).toBe('/projects/add?project=blog');
    await h.user.click(screen.getByRole('button', { name: 'Use this' }));
    await screen.findByRole('heading', { name: 'The project is added.' });
    expect(h.at()).toBe('/projects/add');
  });

  it('does not read the project again when a ready proposal is opened again', async () => {
    const h = renderApp({ at: '/projects', routes });
    await h.client.call('POST /projects/{id}/onboard', { params: { id: 'docs' } });
    act(() => {
      h.go('/projects/add?project=docs');
    });
    await screen.findByRole('button', { name: 'Use this' });
    expect(onboardPosts(h)).toBe(1);
  });

  it('files the setup once, and leaves the button where the keyboard is', async () => {
    const h = renderApp({ at: '/projects/add?project=docs', routes });
    const use = await screen.findByRole('button', { name: 'Use this' });
    const hold = held(h.client, 'POST /projects/{id}/onboard/accept');
    await h.user.click(use);
    await h.user.click(use);
    expect(use).not.toBeDisabled();
    expect(use).toHaveAttribute('aria-disabled', 'true');
    act(() => {
      hold.fail();
    });
    expect(await screen.findByText('Something went wrong inside mandalia.')).toBeInTheDocument();
    expect(use).toHaveFocus();
  });

  it('leads to the projects when another window already used the proposal', async () => {
    const h = renderApp({ at: '/projects/add?project=docs', routes });
    await screen.findByRole('button', { name: 'Use this' });
    await h.client.call('POST /projects/{id}/onboard/accept', { params: { id: 'docs' } });
    await h.user.click(screen.getByRole('button', { name: 'Use this' }));
    await h.user.click(await screen.findByRole('button', { name: 'Reload' }));
    expect(h.at()).toBe('/projects');
  });
});

describe('where the keyboard is on a new screen of the setup', () => {
  it('goes to the heading of the proposal, and of the last page', async () => {
    const h = await openWizard();
    await chooseFolder(h, 'Your folder', 'code', 'blog');
    await screen.findByRole('button', { name: 'Use this' });
    // The page takes the keyboard in an effect, which may run after the button is already there to be found.
    await waitFor(() => {
      expect(screen.getByRole('heading', { level: 1 })).toHaveFocus();
    });
    await h.user.click(screen.getByRole('button', { name: 'Use this' }));
    const added = await screen.findByRole('heading', { name: 'The project is added.' });
    await waitFor(() => {
      expect(added).toHaveFocus();
    });
  });
});
