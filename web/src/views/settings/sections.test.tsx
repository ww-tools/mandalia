// The sections that bring their own controls: accounts and credentials, agents, folders, workers, modules, backups,
// the Look with its live preview, Advanced and About. Each has its empty state and its error state.
// enforces: U1, U2, U4, U6, A22
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderSettings } from './testkit.tsx';

async function open(at: string, options: Parameters<typeof renderSettings>[1] = {}) {
  const h = renderSettings(at, options);
  await screen.findByRole('heading', { level: 2, name: /./ });
  return h;
}

describe('AI provider', () => {
  it('lists the connected account, the credential as stored, and never shows its value', async () => {
    // enforces: A22
    const { container } = await open('/settings/ai_provider');
    expect(await screen.findByText('Signed in as you@example.com.')).toBeInTheDocument();
    expect(screen.getByText('It can use these models: small-model, large-model.')).toBeInTheDocument();
    expect(await screen.findByText('Stored. The value is never shown again.')).toBeInTheDocument();
    expect(container.querySelector('input[type="password"]')).toBeNull();
  });

  it('tests the credential and shows the result with a sign and words', async () => {
    const { user } = await open('/settings/ai_provider');
    await user.click(await screen.findByRole('button', { name: 'Test it' }));
    expect(await screen.findByText('Works. The provider accepted it.')).toBeInTheDocument();
  });

  it('shows a failed test as "Did not work"', async () => {
    const { user, kernel } = await open('/settings/ai_provider');
    kernel.state.badSecrets.add('runtime.main.api_key');
    await user.click(await screen.findByRole('button', { name: 'Test it' }));
    expect(await screen.findByText('Did not work. The provider did not accept it.')).toBeInTheDocument();
  });

  it('replaces the credential through a write-only field and forgets the value', async () => {
    const { user, kernel } = await open('/settings/ai_provider');
    await user.click(await screen.findByRole('button', { name: 'Replace' }));
    const field = screen.getByPlaceholderText('Paste it here');
    expect(field).toHaveAttribute('type', 'password');
    await user.type(field, 'fresh-value-1');
    await user.click(screen.getByRole('button', { name: 'Store it' }));
    await screen.findByText('Stored. The value is never shown again.');
    const put = kernel.calls.find((c) => c.method === 'PUT');
    expect(put?.path).toBe('/secrets/runtime.main.api_key');
    expect(document.body.innerHTML).not.toContain('fresh-value-1');
  });

  it('shows a refused value beside the field, with what it means', async () => {
    const { user, kernel } = await open('/settings/ai_provider');
    kernel.failNext('PUT', '/secrets/', 'secret_rejected', 422);
    await user.click(await screen.findByRole('button', { name: 'Replace' }));
    await user.type(screen.getByPlaceholderText('Paste it here'), 'x');
    await user.click(screen.getByRole('button', { name: 'Store it' }));
    expect(await screen.findByText(/That value was not stored\./)).toBeInTheDocument();
  });

  it('removes a credential only after asking once, naming what is lost and where to cancel it (U6)', async () => {
    // enforces: U6
    const { user, kernel } = await open('/settings/ai_provider');
    await user.click(await screen.findByRole('button', { name: 'Remove' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/Work that needs it stops/)).toBeInTheDocument();
    expect(within(dialog).getByText(/cancel it at/)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Keep it' })).toHaveFocus();
    await user.click(within(dialog).getByRole('button', { name: 'Keep it' }));
    expect(kernel.state.secrets.find((s) => s.name === 'runtime.main.api_key')?.set).toBe(true);
    await user.click(screen.getByRole('button', { name: 'Remove' }));
    await user.click(await screen.findByRole('button', { name: 'Remove it' }));
    await waitFor(() => {
      expect(kernel.state.secrets.find((s) => s.name === 'runtime.main.api_key')?.set).toBe(false);
    });
    expect(await screen.findByText('Removed.')).toBeInTheDocument();
  });

  it('adds an account: choose, read the terms, paste the key, connect', async () => {
    const { user, kernel } = await open('/settings/ai_provider');
    await user.click(await screen.findByRole('button', { name: 'Add another account' }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: "The provider's subscription" }));
    expect(await screen.findByText(/covered by the provider's own terms/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Go back' }));
    await user.click(screen.getByRole('button', { name: "The provider's metered API" }));
    const key = screen.getByLabelText('API key');
    expect(key).toHaveAttribute('type', 'password');
    await user.type(key, 'good-key');
    await user.click(screen.getByRole('button', { name: 'Connect' }));
    expect(await screen.findByText('Connected.')).toBeInTheDocument();
    expect(kernel.state.setup.accounts).toHaveLength(2);
  });

  it('shows what happened when the provider does not accept the key, with a Try again button', async () => {
    // enforces: U4
    const { user } = await open('/settings/ai_provider');
    await user.click(await screen.findByRole('button', { name: 'Add another account' }));
    await user.click(await screen.findByRole('button', { name: "The provider's metered API" }));
    await user.type(screen.getByLabelText('API key'), 'bad-key');
    await user.click(screen.getByRole('button', { name: 'Connect' }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });

  it('says what to do first when no account is connected, with one button', async () => {
    // enforces: U4
    const { user } = await open('/settings/ai_provider', {
      prepare: (k) => {
        k.state.setup.accounts = [];
      },
    });
    expect(await screen.findByText(/No AI provider is connected yet/)).toBeInTheDocument();
    const buttons = screen.getAllByRole('button', { name: 'Add an AI provider' });
    expect(buttons).toHaveLength(1);
    await user.click(buttons[0] ?? document.body);
    expect(await screen.findByRole('dialog', { name: 'Add an AI provider' })).toBeInTheDocument();
  });

  it('offers the models the account can use for each effort, and the suggestions', async () => {
    const { user, kernel } = await open('/settings/ai_provider');
    const small = await screen.findByLabelText('Model for small efforts');
    expect(within(small).getAllByRole('option').map((o) => o.textContent)).toEqual(expect.arrayContaining(['small-model', 'large-model']));
    await user.click(screen.getByRole('button', { name: 'Use the suggestions' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved.');
    expect(kernel.state.config.values['profiles.small.model']).toBe('small-model');
    expect(kernel.state.config.values['profiles.large.model']).toBe('large-model');
  });
});

describe('Code host', () => {
  it('says what to do first when nothing is connected, and connects with a token', async () => {
    // enforces: U4
    const { user, kernel } = await open('/settings/code_host');
    expect(await screen.findByText(/No code host is connected/)).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Connect a code host' })).toHaveLength(1);
    await user.click(screen.getByRole('button', { name: 'Connect a code host' }));
    await user.click(await screen.findByRole('button', { name: 'GitHub' }));
    await user.type(screen.getByLabelText('Access token'), 'token-1');
    await user.click(screen.getByRole('button', { name: 'Connect' }));
    expect(await screen.findByText('Connected.')).toBeInTheDocument();
    expect(kernel.state.setup.steps.find((s) => s.id === 'forge')?.status.state).toBe('done');
  });

  it('stores the access token through a write-only field', async () => {
    const { user, kernel } = await open('/settings/code_host');
    const field = await screen.findByPlaceholderText('Paste it here');
    await user.type(field, 'ghp-secret');
    await user.click(screen.getByRole('button', { name: 'Store it' }));
    await waitFor(() => {
      expect(kernel.state.secrets.find((s) => s.name === 'forge.github.token')?.set).toBe(true);
    });
    expect(document.body.innerHTML).not.toContain('ghp-secret');
  });
});

describe('Agents', () => {
  it('lists each role with what it does and may touch, its effort, account, model and numbers', async () => {
    await open('/settings/agents');
    expect(await screen.findByText('Builder')).toBeInTheDocument();
    expect(screen.getByText('Reviewer')).toBeInTheDocument();
    expect(screen.getAllByText('Can change files in its own copy of your project.').length).toBe(1);
    expect(screen.getAllByText(/Account: main\. Model: scripted-large\./).length).toBe(6);
    expect(screen.getAllByText(/The first try works 74 percent of the time, over 96 tries\./).length).toBe(1);
  });

  it('shows an error with a Try again button when the roles cannot be read', async () => {
    // enforces: U4
    renderSettings('/settings/agents', {
      prepare: (k) => {
        k.failNext('GET', '/roles', 'server_error', 500);
      },
    });
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});

describe('Folders', () => {
  it('lists the projects and stops using one only after asking, saying the folder is left alone (U6)', async () => {
    // enforces: U6
    const { user, kernel } = await open('/settings/folders');
    expect(await screen.findByText('Where new projects go')).toBeInTheDocument();
    const stops = await screen.findAllByRole('button', { name: 'Stop using' });
    expect(stops).toHaveLength(kernel.state.projects.length);
    await user.click(stops[0] ?? document.body);
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/Its folder and everything in it is left alone\./)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Keep it' }));
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('says what to do first with no projects, with one button', async () => {
    // enforces: U4
    await open('/settings/folders', {
      prepare: (k) => {
        k.state.projects = [];
      },
    });
    expect(await screen.findByText('No projects are added yet. Add one to start.')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Add a project' })).toHaveLength(1);
  });

  it('chooses the folder for new projects with the in-page chooser', async () => {
    const { user } = await open('/settings/folders');
    await user.click(await screen.findByRole('button', { name: 'Choose a folder' }));
    expect(await screen.findByRole('dialog', { name: 'Choose a folder' })).toBeInTheDocument();
  });
});

describe('Workers', () => {
  it('shows the workers now, and a one-time code only once', async () => {
    const { user } = await open('/settings/workers');
    expect(await screen.findByText('This computer')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Add a worker on another computer' }));
    const dialog = await screen.findByRole('dialog', { name: 'Your one-time code' });
    expect(within(dialog).getByLabelText('One-time code')).toHaveTextContent('mock-token-shown-once');
    expect(within(dialog).getByText(/shown only once/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'I have it' }));
    expect(screen.queryByText('mock-token-shown-once')).toBeNull();
  });

  it('says what to do first when no worker runs, with one button', async () => {
    // enforces: U4
    await open('/settings/workers', {
      prepare: (k) => {
        // the Advanced handlers seed workers on first read; mark them as seeded so the list stays empty
        k.state.ext.set('advanced.seeded', true);
        k.state.workers = [];
      },
    });
    expect(await screen.findByText(/No worker is running/)).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Add a worker on another computer' })).toHaveLength(1);
  });
});

describe('Spending', () => {
  it('shows what has been used and the generated limits', async () => {
    await open('/settings/spending');
    expect(await screen.findByLabelText('Keep for you')).toHaveValue('20');
    expect(screen.getByRole('meter', { name: 'AI provider, this week' })).toHaveAttribute('aria-valuenow', '62');
  });
});

describe('Modules', () => {
  it('turns a module on and off', async () => {
    const { user, kernel } = await open('/settings/modules', {
      prepare: (k) => {
        k.state.modules = [{ id: 'example', name: 'Example module', version: '0.1.0', enabled: false, state: 'stopped', ui: [], permissions: ['tickets:read'] }];
      },
    });
    expect(await screen.findByText('It asks to read your requests.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Turn on/ }));
    await waitFor(() => {
      expect(kernel.state.modules[0]?.enabled).toBe(true);
    });
    expect(await screen.findByRole('button', { name: /Turn off/ })).toBeInTheDocument();
  });

  it('shows a module that is not working with a sign and words, not colour alone', async () => {
    const { container } = await open('/settings/modules', {
      prepare: (k) => {
        k.state.modules = [{ id: 'bad', name: 'Bad module', version: '1.0.0', enabled: true, state: 'failing', ui: [], permissions: [] }];
      },
    });
    expect(await screen.findByText('Not working')).toBeInTheDocument();
    expect(container.querySelector('.set-state svg')).not.toBeNull();
  });

  it('says what to do first when there are none, with one button', async () => {
    // enforces: U4
    await open('/settings/modules', {
      prepare: (k) => {
        k.state.modules = [];
      },
    });
    expect(await screen.findByText(/No modules are installed/)).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Look again' })).toHaveLength(1);
  });

  it('shows what happened when a module cannot be changed', async () => {
    // enforces: U4
    const { user, kernel } = await open('/settings/modules', {
      prepare: (k) => {
        k.state.modules = [{ id: 'example', name: 'Example module', version: '0.1.0', enabled: false, state: 'stopped', ui: [], permissions: [] }];
      },
    });
    kernel.failNext('POST', '/modules/example/enable', 'module_failed', 500);
    await user.click(await screen.findByRole('button', { name: /Turn on/ }));
    expect(await screen.findByText('That module could not be changed.')).toBeInTheDocument();
  });
});

describe('Backups', () => {
  it('lists backups, makes one, and restores one only after asking once and saying what is replaced (U6)', async () => {
    // enforces: U6
    const { user, kernel } = await open('/settings/backups', {
      prepare: (k) => {
        k.state.backups = [{ id: 'BK-9', at: '2026-12-21T08:00:00.000Z', size_bytes: 47_900_000, kind: 'automatic', verified: true }];
      },
    });
    expect(await screen.findByText('Checked: it restores.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Back up now' }));
    expect(await screen.findByText('Backup made.')).toBeInTheDocument();
    expect(kernel.state.backups).toHaveLength(2);
    await user.click(screen.getAllByRole('button', { name: /Restore/ })[1] ?? document.body);
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/is replaced by what the backup holds\. This cannot be undone\./)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Restore it' }));
    expect(await screen.findByText('Restored. Restart to finish.')).toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Restart to apply' })).toBeInTheDocument();
  });

  it('says what to do first when there are none, with one button', async () => {
    // enforces: U4
    const { user, kernel } = await open('/settings/backups', {
      prepare: (k) => {
        k.state.backups = [];
      },
    });
    expect(await screen.findByText(/There are no backups yet/)).toBeInTheDocument();
    const buttons = screen.getAllByRole('button', { name: 'Back up now' });
    expect(buttons).toHaveLength(1);
    await user.click(buttons[0] ?? document.body);
    await waitFor(() => {
      expect(kernel.state.backups).toHaveLength(1);
    });
  });

  it('shows what happened when a backup fails, with a Try again button', async () => {
    // enforces: U4
    const { user } = await open('/settings/backups', { scenario: 'backupFails' });
    await user.click(await screen.findByRole('button', { name: 'Back up now' }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByText('The backup was not made.')).toBeInTheDocument();
    expect(within(alert).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});

describe('Look', () => {
  it('applies a choice at once: no restart, no confirmation, and the page changes', async () => {
    const { user, kernel } = await open('/settings/look');
    expect(screen.getByRole('region', { name: 'How it will look' })).toBeInTheDocument();
    await user.click(await screen.findByLabelText('By lamplight'));
    expect(document.documentElement.getAttribute('data-mode')).toBe('eve');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.queryByRole('region', { name: 'Restart to apply' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull();
    await waitFor(() => {
      expect(kernel.state.personal.look.light).toBe('lamplight');
    });
  });

  it('changes colours, the size of the words and the name', async () => {
    const { user, kernel } = await open('/settings/look');
    await user.click(await screen.findByLabelText('Sage and cream'));
    await user.click(screen.getByLabelText('Largest'));
    expect(document.documentElement.getAttribute('data-size')).toBe('xl');
    const name = screen.getByLabelText('What mandalia calls you');
    await user.clear(name);
    await user.type(name, 'Pip');
    await user.tab();
    await waitFor(() => {
      expect(kernel.state.personal.you.name).toBe('Pip');
    });
    expect(kernel.state.personal.look.colours).toBe('sage-and-cream');
  });

  it('shows every personal setting, and never offers the mark', async () => {
    const { container } = await open('/settings/look');
    const keys = ['you.name', 'you.greeting', 'look.colours', 'look.light', 'look.typefaces', 'look.text_size', 'look.rows', 'look.movement', 'look.contrast', 'look.paper_grain', 'notice.when_needed', 'notice.quiet_from', 'notice.quiet_until', 'activity.detail', 'home.landing', 'home.activity_shown', 'formats.clock', 'formats.week_starts', 'formats.date', 'formats.currency_sign'];
    for (const k of keys) expect(container.querySelector(`[data-key="${k}"]`)).not.toBeNull();
    expect(container.querySelector('[data-key*="mark"]')).toBeNull();
    expect(screen.getByText(/The mandalia mark is the logo/)).toBeInTheDocument();
  });

  it('shows a badly written quiet hour beside its field once the person leaves it', async () => {
    const { user } = await open('/settings/look');
    const field = await screen.findByLabelText('Quiet from');
    await user.type(field, '25:99');
    expect(field).toHaveValue('25:99');
    await user.tab();
    expect(await screen.findByText('Use a time such as 22:00.')).toBeInTheDocument();
  });

  it('lets a quiet hour be typed a character at a time, and keeps it once it is whole', async () => {
    const { user, kernel } = await open('/settings/look');
    const field = await screen.findByLabelText('Quiet from');
    await user.type(field, '22:30');
    expect(field).toHaveValue('22:30');
    await user.tab();
    await waitFor(() => {
      expect(kernel.state.personal.notice.quiet_from).toBe('22:30');
    });
    expect(screen.queryByText('Use a time such as 22:00.')).toBeNull();
  });

  it('says so, with a way to try again, when a personal choice is not kept', async () => {
    // enforces: U4
    const { user, kernel } = await open('/settings/look');
    const field = await screen.findByLabelText('Quiet from');
    kernel.down = true;
    await user.type(field, '22:30');
    await user.tab();
    expect(await screen.findByRole('button', { name: 'Try again now' })).toBeInTheDocument();
    kernel.down = false;
    await user.click(screen.getByRole('button', { name: 'Try again now' }));
    await waitFor(() => {
      expect(kernel.state.personal.notice.quiet_from).toBe('22:30');
    });
    expect(screen.queryByRole('button', { name: 'Try again now' })).toBeNull();
  });
});

describe('Advanced', () => {
  it('shows the flags, the raw configuration and the audit log, read-only', async () => {
    // enforces: U8
    const { container } = await open('/settings/advanced');
    expect(await screen.findByText('Flags of this release')).toBeInTheDocument();
    expect(await screen.findByText('scripted_runtime')).toBeInTheDocument();
    expect(container.querySelector('.set-raw')?.textContent).toContain('limits.max_parallel = 4');
    expect(container.querySelector('.set-raw')?.textContent).not.toContain('api_key');
    expect(await screen.findByText(/Version 7: Changed Publishing\./)).toBeInTheDocument();
    expect(container.querySelector('input, textarea')).toBeNull();
  });

  it('shows an error with a Try again button when the flags cannot be read', async () => {
    // enforces: U4
    renderSettings('/settings/advanced', {
      prepare: (k) => {
        k.failNext('GET', '/about', 'server_error', 500);
      },
    });
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});

describe('About', () => {
  it('shows the version, the digest with the words that it is the same everywhere, and the fingerprint', async () => {
    const { kernel } = await open('/settings/about');
    expect(await screen.findByText(`Version ${kernel.state.instance.version}.`)).toBeInTheDocument();
    expect(screen.getByText(kernel.state.instance.engine_digest)).toBeInTheDocument();
    expect(screen.getByText('This is the same on every installation of this version. If yours differs, it is not this version.')).toBeInTheDocument();
    expect(screen.getByText(kernel.state.instance.settings_fingerprint)).toBeInTheDocument();
  });

  it('says that this version is not signed, how to remove it, and lists the font licences', async () => {
    await open('/settings/about');
    expect(await screen.findByText('This version is not signed.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'How to remove mandalia' })).toBeInTheDocument();
    expect(screen.getByText('Your projects and their folders stay where they are.')).toBeInTheDocument();
    expect(screen.getByText(/Averia Serif Libre, version .*: OFL-1\.1\./)).toBeInTheDocument();
  });

  it('checks for a new version in a chosen folder, and installs it only after asking once', async () => {
    // enforces: U6
    const { user, kernel } = await open('/settings/about');
    await user.click(await screen.findByRole('button', { name: 'Check for a new version' }));
    const dialog = await screen.findByRole('dialog', { name: 'Where is the new version?' });
    const first = await within(dialog).findAllByRole('button', { name: /^Open / });
    await user.click(first[0] ?? document.body);
    await user.click(await within(dialog).findByRole('button', { name: 'Use this folder' }));
    expect(await screen.findByText('Version 0.5.0 is ready to install.')).toBeInTheDocument();
    expect(screen.getByText('It is installed only after you say yes.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Install version 0.5.0' }));
    const ask = await screen.findByRole('dialog');
    expect(within(ask).getByRole('button', { name: 'Not now' })).toHaveFocus();
    await user.click(within(ask).getByRole('button', { name: 'Install version 0.5.0' }));
    expect(await screen.findByText(/Installing version 0\.5\.0/)).toBeInTheDocument();
    expect(kernel.state.upgrade.state).toBe('applying');
  });

  it('says what happened when a new version is refused, and offers another folder', async () => {
    // enforces: U4
    const { user } = await open('/settings/about', { scenario: 'upgradeRefused' });
    await user.click(await screen.findByRole('button', { name: 'Check for a new version' }));
    const dialog = await screen.findByRole('dialog');
    await user.click((await within(dialog).findAllByRole('button', { name: /^Open / }))[0] ?? document.body);
    await user.click(await within(dialog).findByRole('button', { name: 'Use this folder' }));
    expect(await screen.findByText('That version was not installed.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Choose another file' })).toBeInTheDocument();
  });
});
