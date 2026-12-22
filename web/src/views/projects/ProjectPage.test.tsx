// A project's page: its folder, its Settings (checks, services, schedules, notes for agents), saving files a request,
// and stopping its use with the folder left alone.
// enforces: U4 (empty and error states), U6 (stopping names what is lost and asks once; the folder is left alone),
// spec 11-app 5 (saving files a request), A26 (44 px controls and focus are the primitives', used here)
import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderApp } from '../../test/render.tsx';
import type { Harness } from '../../test/render.tsx';
import { routes } from './index.tsx';
import { must } from './must.test-helper.ts';

/** The tests own their services and schedules: the shared seed is filled by other views and may change. */
function ownServices(h: Harness): void {
  const since = new Date().toISOString();
  h.kernel.state.services = [
    { id: 'svc-site', project: 'my-site', name: 'Preview of my-site', enabled: true, route: '/svc/my-site/', port: 3000, status: { state: 'running', since } },
    { id: 'svc-api', project: 'shop-api', name: 'Shop API', enabled: true, route: '/svc/shop-api/', port: 4000, status: { state: 'failing', restarts_last_hour: 4, reason: 'It exits as soon as it starts' } },
    { id: 'svc-docs', project: 'docs', name: 'Docs preview', enabled: false, route: '/svc/docs/', port: 4100, status: { state: 'stopped' } },
  ];
  h.kernel.state.schedules = [
    { id: 'sch-week', project: 'docs', name: 'weekly-link-check', cron: '0 6 * * 1', when: 'Every Monday at 6', enabled: false, overlap: 'queue', catch_up: 'none', last_run: null, next_at: null },
  ];
}

async function open(id: string, scenario: 'default' | 'empty' = 'default', prepare?: (h: Harness) => void): Promise<Harness> {
  const h = renderApp({ at: `/projects/${id}`, scenario, routes });
  prepare?.(h);
  await screen.findByRole('heading', { level: 1, name: id });
  return h;
}

async function removeCheck(h: Harness, name: string): Promise<void> {
  const row = (await screen.findByText(name, { selector: 'li span' })).closest('li');
  if (row === null) throw new Error('no row');
  await h.user.click(within(row).getByText('Details'));
  await h.user.click(within(row).getByRole('button', { name: `Remove ${name}` }));
}

describe('a project page', () => {
  it('shows the folder and the four sections of Settings', async () => {
    await open('my-site');
    expect(screen.getByText('It lives in C:\\Users\\you\\code\\my-site.')).toBeInTheDocument();
    for (const name of ['Checks', 'Services', 'Schedules', 'Notes for agents']) expect(await screen.findByRole('heading', { level: 2, name })).toBeInTheDocument();
    expect(await screen.findByText('Tests', { selector: 'li span' })).toBeInTheDocument();
    expect(screen.getByText('Lint', { selector: 'li span' })).toBeInTheDocument();
  });

  it('says what happened when the project is not there', async () => {
    renderApp({ at: '/projects/ghost', routes });
    expect(await screen.findByText('That could not be found.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Go to Home' })).toBeInTheDocument();
  });

  it('says there is nothing to change yet for a project that is not set up, and goes to its setup', async () => {
    const h = renderApp({ at: '/projects/add', routes });
    await screen.findByText('How do you want to add it?');
    await h.user.click(screen.getByRole('button', { name: 'Choose a folder on this computer' }));
    for (const name of ['Your folder', 'code', 'blog']) await h.user.click(await screen.findByRole('button', { name: `Open ${name}` }));
    await h.user.click(await screen.findByRole('button', { name: 'Use this folder' }));
    await h.user.click(await screen.findByRole('button', { name: 'Not now' }));
    const list = await screen.findByRole('list', { name: 'Your projects' });
    await h.user.click(within(list).getByRole('button', { name: /^blog/ }));
    expect(await screen.findByText('This project has no saved setup yet, so there is nothing to change here.')).toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'Set up this project' }));
    expect(await screen.findByRole('heading', { name: 'How this project will be checked' })).toBeInTheDocument();
    expect(await screen.findByText('Tests: It ran and passed.')).toBeInTheDocument();
  });
});

describe('services and schedules', () => {
  it("lists this project's services and schedules in words, and no other project's", async () => {
    const h = renderApp({ at: '/projects/shop-api', routes });
    ownServices(h);
    await screen.findByRole('heading', { level: 1, name: 'shop-api' });
    const services = await screen.findByRole('list', { name: 'Services' });
    expect(within(services).getAllByRole('listitem')).toHaveLength(1);
    expect(services).toHaveTextContent('Shop API');
    expect(services).toHaveTextContent('Failing: It exits as soon as it starts');
    expect(services).not.toHaveTextContent('Preview of my-site');
    expect(screen.getByText('This project has no schedules.')).toBeInTheDocument();
    await h.user.click(screen.getByRole('link', { name: 'All projects' }));
    const list = await screen.findByRole('list', { name: 'Your projects' });
    await h.user.click(within(list).getByRole('button', { name: /^docs/ }));
    expect(await screen.findByRole('list', { name: 'Services' })).toHaveTextContent('Docs previewSwitched off');
    expect(screen.getByRole('list', { name: 'Schedules' })).toHaveTextContent('Every Monday at 6 · Off');
  });

  it('says when there are none', async () => {
    const h = renderApp({ at: '/projects/shop-api', routes });
    ownServices(h);
    await screen.findByRole('list', { name: 'Services' });
    h.kernel.state.services = [];
    await h.user.click(screen.getByRole('link', { name: 'All projects' }));
    const list = await screen.findByRole('list', { name: 'Your projects' });
    await h.user.click(within(list).getByRole('button', { name: /^shop-api/ }));
    expect(await screen.findByText('This project runs no services.')).toBeInTheDocument();
    expect(screen.getByText('This project has no schedules.')).toBeInTheDocument();
  });

  it('says what happened when services cannot be read, and tries again', async () => {
    const h = renderApp({ at: '/projects/my-site', routes });
    ownServices(h);
    h.kernel.failNext('GET', '/services', 'server_error', 500);
    expect(await screen.findByText('Something went wrong inside mandalia.')).toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('list', { name: 'Services' })).toHaveTextContent('Preview of my-site');
  });
});

describe('saving the settings', () => {
  it('keeps Save as a request off until something changes, and says so', async () => {
    await open('my-site');
    const save = await screen.findByRole('button', { name: 'Save as a request' });
    expect(save).toHaveAttribute('aria-disabled', 'true');
    expect(screen.getByText('Nothing has changed yet.')).toBeInTheDocument();
  });

  it('files a request with the new notes and checks in the kernel format, and links to it', async () => {
    const h = await open('my-site');
    await removeCheck(h, 'Lint');
    await h.user.type(screen.getByLabelText('File with notes the workers read before every request'), 'docs/notes');
    await h.user.click(screen.getByRole('button', { name: 'Save as a request' }));
    expect(await screen.findByText('Your change was filed as a request: Change how my-site is checked.')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'See the request' })).toHaveAttribute('href', expect.stringMatching(/^#\/requests\//));
    const text = h.kernel.state.manifests.get('my-site')?.text ?? '';
    expect(text).toContain('[[gate]]\nid = "tests"\nstage = "full"\nrun = "npm test"');
    expect(text).toContain('[brief]\nnotes = "docs/notes"');
    expect(text).not.toContain('lint');
    expect(text).toContain('key = "SITE"');
    // the form starts again from what was saved
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Save as a request' })).toHaveAttribute('aria-disabled', 'true');
    });
  });

  it('adds a check from the keyboard and asks for both parts before saving', async () => {
    const h = await open('my-site');
    await h.user.click(await screen.findByRole('button', { name: 'Add a check' }));
    await h.user.click(screen.getByRole('button', { name: 'Save as a request' }));
    expect(await screen.findAllByText('Give the check a name and say how it runs.')).toHaveLength(2);
    expect(h.kernel.calls.some((c) => c.method === 'POST' && c.path === '/projects/my-site/manifest')).toBe(false);
    const names = screen.getAllByLabelText('Name of the check');
    const commands = screen.getAllByLabelText('How it runs');
    await h.user.type(must(names[names.length - 1], 'field'), 'Spelling');
    await h.user.type(must(commands[commands.length - 1], 'field'), 'npm run spell');
    await h.user.click(screen.getByRole('button', { name: 'Save as a request' }));
    expect(await screen.findByText(/Your change was filed as a request/)).toBeInTheDocument();
    expect(h.kernel.state.manifests.get('my-site')?.text).toContain('id = "spelling"');
  });

  it('removes a check, and refuses two with the same name', async () => {
    const h = await open('my-site');
    await removeCheck(h, 'Lint');
    expect(screen.queryByText('Lint', { selector: 'li span' })).not.toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'Add a check' }));
    const names = screen.getAllByLabelText('Name of the check');
    const commands = screen.getAllByLabelText('How it runs');
    await h.user.type(must(names[names.length - 1], 'field'), 'Tests');
    await h.user.type(must(commands[commands.length - 1], 'field'), 'npm run again');
    await h.user.click(screen.getByRole('button', { name: 'Save as a request' }));
    expect(await screen.findByText('Another check already has this name.')).toBeInTheDocument();
    expect(h.kernel.calls.some((c) => c.method === 'POST' && c.path === '/projects/my-site/manifest')).toBe(false);
  });

  it('says what happened when saving fails and tries again', async () => {
    const h = await open('my-site');
    await removeCheck(h, 'Lint');
    h.kernel.failNext('POST', '/projects/my-site/manifest', 'server_error', 500);
    await h.user.click(screen.getByRole('button', { name: 'Save as a request' }));
    expect(await screen.findByText('Something went wrong inside mandalia.')).toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText(/Your change was filed as a request/)).toBeInTheDocument();
  });

  it('says what happened when the setup changed under the person, and reloads', async () => {
    const h = await open('my-site');
    await removeCheck(h, 'Lint');
    const m = h.kernel.state.manifests.get('my-site');
    if (m === undefined) throw new Error('no saved setup');
    m.version += 1;
    await h.user.click(screen.getByRole('button', { name: 'Save as a request' }));
    expect(await screen.findByText('The settings changed after you opened them.')).toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'Reload the settings' }));
    await waitFor(() => {
      expect(screen.getByText('Lint', { selector: 'li span' })).toBeInTheDocument();
    });
  });
});

describe('stopping the use of a project', () => {
  it('asks once, says the folder is left alone, and keeps the project when the person keeps it', async () => {
    const h = await open('docs');
    await h.user.click(screen.getByRole('button', { name: 'Stop using this project' }));
    const dialog = screen.getByRole('dialog', { name: 'Stop using docs?' });
    expect(dialog).toHaveTextContent('The folder C:\\Users\\you\\mandalia\\docs and everything in it stays where it is.');
    expect(within(dialog).getByRole('button', { name: 'Keep the project' })).toHaveFocus();
    await h.user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(h.kernel.state.projects.some((p) => p.id === 'docs')).toBe(true);
  });

  it('stops using it, goes back to the list and leaves the other projects', async () => {
    const h = await open('docs', 'default', (x) => {
      for (const t of x.kernel.state.tickets) if (t.project === 'docs') t.stage = 'published';
    });
    await h.user.click(screen.getByRole('button', { name: 'Stop using this project' }));
    await h.user.click(screen.getByRole('button', { name: 'Stop using it' }));
    const list = await screen.findByRole('list', { name: 'Your projects' });
    expect(within(list).queryByRole('button', { name: /^docs/ })).not.toBeInTheDocument();
    expect(within(list).getAllByRole('listitem')).toHaveLength(2);
    expect(h.kernel.state.projects.map((p) => p.id)).not.toContain('docs');
  });

  it('says that unfinished work has to be ended first, and the project stays', async () => {
    const h = await open('docs');
    await h.user.click(screen.getByRole('button', { name: 'Stop using this project' }));
    await h.user.click(screen.getByRole('button', { name: 'Stop using it' }));
    expect(await screen.findByText(/Cancel or finish it first/)).toBeInTheDocument();
    expect(h.kernel.state.projects.some((p) => p.id === 'docs')).toBe(true);
  });

  it('says what happened when it cannot be stopped, and the project stays', async () => {
    const h = await open('docs');
    h.kernel.failNext('DELETE', '/projects/docs', 'server_error', 500);
    await h.user.click(screen.getByRole('button', { name: 'Stop using this project' }));
    await h.user.click(screen.getByRole('button', { name: 'Stop using it' }));
    expect(await screen.findByText('Something went wrong inside mandalia.')).toBeInTheDocument();
    expect(h.kernel.state.projects.some((p) => p.id === 'docs')).toBe(true);
  });
});

describe('a setup that is filed and not yet published', () => {
  it('is said to be on its way, not missing', async () => {
    const h = renderApp({ at: '/projects', routes });
    await h.client.call('POST /projects/{id}/onboard', { params: { id: 'docs' } });
    await h.client.call('POST /projects/{id}/onboard/accept', { params: { id: 'docs' } });
    // the kernel saves nothing until the request is published
    h.kernel.state.manifests.set('docs', { text: '', version: 0 });
    act(() => {
      h.go('/projects/docs');
    });
    expect(await screen.findByText('The setup of this project is filed as a request. It applies once that request is published.')).toBeInTheDocument();
    expect(screen.queryByText(/no saved setup yet/)).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Set up this project again' })).toBeInTheDocument();
  });
});
