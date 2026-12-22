// enforces: U4 (an error says what happened and what it means), U6 (nothing is lost by a click), A18 (a folder can
// always be typed, and can be chosen from a list in the page). Spec 10 sections 1 and 3.0.
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderSetup } from './test-harness.tsx';

const h1 = (name: string | RegExp): Promise<HTMLElement> => screen.findByRole('heading', { level: 1, name });
const APP = 'C:\\Users\\you\\AppData\\Local\\Programs';

describe('Folders', () => {
  it('has every box filled in, and says what it checked as the person typed', async () => {
    renderSetup({ at: '/setup/folders' });
    await h1('Where should things go?');
    expect(screen.getByLabelText('The application')).toHaveValue(APP);
    expect(screen.getByLabelText('New projects')).toHaveValue('C:\\Users\\you\\mandalia');
    const notes = screen.getByRole('complementary', { name: 'Setup notes' });
    expect(within(notes).getByText(`mandalia will go in ${APP}\\mandalia.`)).toBeInTheDocument();
    expect(within(notes).getByText('Checked as you type')).toBeInTheDocument();
    expect(within(notes).getByText('Made at part 3, and not before')).toBeInTheDocument();
    expect(within(notes).getByText('Uninstalling puts back everything on this list.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Check these folders' })).toBeEnabled();
    expect(screen.getByRole('button', { name: 'Keep every suggestion and go to Install' })).toBeInTheDocument();
  });

  it('says at once when a typed folder cannot work, with a sign and words, and the server has the last word', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/folders' });
    await h1('Where should things go?');
    const field = screen.getByLabelText('New projects');
    await user.clear(field);
    await user.type(field, 'projects');
    expect(screen.getByText('Write the whole folder, starting from the drive.')).toBeInTheDocument();
    expect(field).toHaveAttribute('aria-invalid', 'true');
    expect(within(screen.getByRole('complementary', { name: 'Setup notes' })).getByText('The projects folder: Write the whole folder, starting from the drive.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Check these folders' }));
    const alert = await screen.findByText('That answer needs a change.');
    expect(alert).toBeInTheDocument();
    expect(screen.getByText(/projects folder: write the whole folder/)).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Where should things go?' })).toBeInTheDocument();
    expect(wizard.snapshot().state.answers.folders.projects).toBe('');
  });

  it('chooses a folder from the list in the page, with the keyboard, and Escape leaves without choosing', async () => {
    const { user } = renderSetup({ at: '/setup/folders' });
    await h1('Where should things go?');
    const choose = screen.getAllByRole('button', { name: 'Choose a folder' })[0];
    expect(choose).toBeDefined();
    if (choose === undefined) return;
    await user.click(choose);
    const dialog = await screen.findByRole('dialog', { name: 'Where should mandalia be installed?' });
    await user.click(within(dialog).getByRole('button', { name: 'Your user folder' }));
    await within(dialog).findByText('You are in C:\\Users\\you.');
    // names of folders only, as buttons
    expect(within(dialog).getByRole('button', { name: 'Open Documents' })).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Open code' }));
    await within(dialog).findByText('You are in C:\\Users\\you\\code.');
    await user.click(within(dialog).getByRole('button', { name: 'Use this folder' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByLabelText('The application')).toHaveValue('C:\\Users\\you\\code');
    expect(choose).toHaveFocus();
    await user.click(choose);
    await screen.findByRole('dialog');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByLabelText('The application')).toHaveValue('C:\\Users\\you\\code');
  });

  it('adds and removes a project that is already on this computer, without touching anything', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/folders' });
    await h1('Where should things go?');
    await user.click(screen.getByRole('button', { name: 'Add a folder' }));
    const dialog = await screen.findByRole('dialog', { name: 'Which folder holds the project?' });
    await user.click(within(dialog).getByRole('button', { name: 'Your user folder' }));
    await within(dialog).findByText('You are in C:\\Users\\you.');
    await user.click(within(dialog).getByRole('button', { name: 'Open code' }));
    await user.click(await within(dialog).findByRole('button', { name: 'Open my-site' }));
    await user.click(within(dialog).getByRole('button', { name: 'Use this folder' }));
    expect(screen.getByLabelText('Project folder 1')).toHaveValue('C:\\Users\\you\\code\\my-site');
    expect(within(screen.getByRole('complementary', { name: 'Setup notes' })).getByText('C:\\Users\\you\\code\\my-site will be noted. Nothing in it will be changed.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Add another' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Remove C:\\Users\\you\\code\\my-site' }));
    expect(screen.queryByLabelText('Project folder 1')).toBeNull();
    expect(wizard.calls.filter((c) => c.method === 'POST' && c.path === '/api/answers')).toHaveLength(0);
  });

  it('keeps what was typed when the person goes Back and forward again', async () => {
    const { user } = renderSetup({ at: '/setup/folders' });
    await h1('Where should things go?');
    const field = screen.getByLabelText('New projects');
    await user.clear(field);
    await user.type(field, 'C:\\Work');
    await user.click(screen.getByRole('button', { name: 'Back' }));
    await h1('Make it yours');
    await user.click(screen.getByRole('button', { name: 'Next: where things go' }));
    await h1('Where should things go?');
    expect(screen.getByLabelText('New projects')).toHaveValue('C:\\Work');
  });

  it('keeps every suggestion, checks the computer too, and lands on Install', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/folders' });
    await h1('Where should things go?');
    const field = screen.getByLabelText('New projects');
    await user.clear(field);
    await user.type(field, 'C:\\Work');
    await user.click(screen.getByRole('button', { name: 'Keep every suggestion and go to Install' }));
    await h1('What mandalia needs');
    const saved = wizard.calls.filter((c) => c.path === '/api/answers');
    expect(saved).toHaveLength(1);
    expect(JSON.parse(saved[0]?.body ?? '{}')).toMatchObject({ folders: { install: '', projects: '', repositories: [] } });
    expect(wizard.snapshot().state.steps.find((s) => s.id === 'preflight')?.status).toBe('done');
  });

  it('stops at the Check page when keeping every suggestion meets a failed check', async () => {
    const { user } = renderSetup({ at: '/setup/folders', preflight: 'fail' });
    await h1('Where should things go?');
    await user.click(screen.getByRole('button', { name: 'Keep every suggestion and go to Install' }));
    await h1('Check this computer');
    expect(await screen.findByText('Port 7700 is used by another program.')).toBeInTheDocument();
    expect(screen.getByText('Choose another port on the Name and port page.')).toBeInTheDocument();
  });

  it('shows a failed folder check with what to do, and a button to check again', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/folders' });
    await h1('Where should things go?');
    await user.click(screen.getByRole('button', { name: 'Add a folder' }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: 'Your user folder' }));
    await within(dialog).findByText('You are in C:\\Users\\you.');
    await user.click(within(dialog).getByRole('button', { name: 'Use this folder' }));
    const row = screen.getByLabelText('Project folder 1');
    await user.clear(row);
    await user.type(row, 'C:\\missing-project');
    await user.click(screen.getByRole('button', { name: 'Check these folders' }));
    expect(await screen.findByText('One of the checks did not pass.')).toBeInTheDocument();
    expect(screen.getByText('Choose a folder that exists, or remove it.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 1, name: 'Where should things go?' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Remove C:\\missing-project' }));
    await user.click(screen.getByRole('button', { name: 'Check these folders' }));
    await h1('Check this computer');
    expect(wizard.snapshot().state.answers.folders.repositories).toEqual([]);
  });

  it('shows the application folder, not asks for it, once mandalia is installed', async () => {
    renderSetup({ at: '/setup/folders', installed: true });
    await h1('Where should things go?');
    expect(screen.queryByLabelText('The application')).toBeNull();
    expect(screen.getByText('mandalia is installed in')).toBeInTheDocument();
    expect(screen.getByText('To move it, uninstall it and set it up again. Your settings and keys are kept.')).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByLabelText('New projects')).toBeInTheDocument();
    });
  });
});
