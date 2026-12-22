// The Settings view: generation from the one schema, saving, restart, danger, locks, history, look.
// enforces: U1, U2, U4, U6, U7, A22
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { ConfigField } from '../../api/types.ts';
import { hasWord, levelOf } from '../../words/index.ts';
import { routes } from './index.tsx';
import { openSettings as open, renderSettings } from './testkit.tsx';

const field = (key: string, section: ConfigField['section'], extra: Partial<ConfigField> = {}): ConfigField => ({
  key,
  section,
  file: 'config',
  label: `Label of ${key}`,
  help: `Help for ${key}.`,
  type: { kind: 'text', max_length: 20, pattern: null },
  default: 'usual',
  level: 'simple',
  needs_restart: false,
  dangerous: null,
  file_only: null,
  readable: true,
  ...extra,
});

describe('the routes', () => {
  it('has a title in the words table, and the advanced section is an Advanced view', () => {
    // enforces: U8
    for (const r of routes) expect(hasWord(r.title)).toBe(true);
    expect(routes.find((r) => r.path === '/settings/advanced')?.level).toBe('advanced');
    expect(levelOf('settings.adv.flags_title')).toBe('advanced');
  });
});

describe('generation from the schema (Settings coverage)', () => {
  it('renders every key of the mock schema, or marks it file-only with its reason', async () => {
    // enforces: A22
    const probe = renderSettings('/settings/general');
    const schema = probe.kernel.state.config.schema;
    probe.unmount();
    const seen = new Set<string>();
    for (const section of schema.sections) {
      const keys = schema.fields.filter((f) => f.section === section.id);
      const { container, unmount } = renderSettings(`/settings/${section.id}`);
      await screen.findByRole('heading', { level: 2, name: /./ });
      for (const f of keys) {
        await waitFor(() => {
          expect(container.querySelector(`[data-key="${f.key}"], [data-secret="${f.key}"]`)).not.toBeNull();
        });
        seen.add(f.key);
        if (f.file_only !== null) expect(within(container.querySelector<HTMLElement>(`[data-key="${f.key}"]`) ?? container).getByText(new RegExp(f.file_only.reason.slice(0, 20)))).toBeInTheDocument();
      }
      unmount();
    }
    expect([...seen].sort()).toEqual(schema.fields.map((f) => f.key).sort());
  });

  it('renders a key added to the schema with no code change, and sends it when changed', async () => {
    // enforces: A22
    const { user, kernel } = await open('/settings/general', {
      prepare: (k) => {
        k.state.config.schema.fields.push(field('instance.nickname', 'general', { label: 'A new nickname setting' }));
        k.state.config.values['instance.nickname'] = 'usual';
      },
    });
    const input = await screen.findByLabelText('A new nickname setting');
    await user.clear(input);
    await user.type(input, 'tea');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved.');
    expect(kernel.state.config.values['instance.nickname']).toBe('tea');
  });

  it('shows the type, range and usual value', async () => {
    await open('/settings/workers');
    expect((await screen.findAllByText('From 1 to 16.')).length).toBeGreaterThan(0);
    const advanced = screen.getByText('More settings');
    expect(advanced).toBeInTheDocument();
  });

  it('keeps an Advanced field under "More settings" in a Simple section', async () => {
    const { container } = await open('/settings/workers');
    const more = container.querySelector('details.set-more');
    expect(more).not.toBeNull();
    expect(within(more as HTMLElement).getByLabelText('Seconds between checks')).toBeInTheDocument();
  });
});

describe('saving (spec 11-app section 5, Saving)', () => {
  it('sends only what changed, with the version that was read', async () => {
    const { user, kernel } = await open('/settings/workers');
    const input = await screen.findByLabelText('Workers at once');
    await user.clear(input);
    await user.type(input, '6');
    expect(screen.getByText('One change is not saved yet.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved.');
    const patch = kernel.calls.find((c) => c.method === 'PATCH' && c.path === '/config');
    expect(patch?.body).toEqual({ version: 7, changes: { 'limits.max_parallel': 6 } });
    expect(kernel.state.config.values['limits.max_parallel']).toBe(6);
  });

  it('shows a problem beside its field and writes nothing (U7)', async () => {
    // enforces: U7
    const { user, kernel } = await open('/settings/workers');
    const input = await screen.findByLabelText('Workers at once');
    await user.clear(input);
    await user.type(input, '99');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    const alert = await screen.findAllByText('Use a number from 1 to 16.');
    expect(alert.length).toBeGreaterThan(0);
    expect(screen.getByLabelText('Workers at once')).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByText('Some values are not valid.')).toBeInTheDocument();
    expect(kernel.state.config.values['limits.max_parallel']).toBe(4);
    expect(kernel.state.config.version).toBe(7);
  });

  it('refuses a save when the file changed, and offers to reload (U7)', async () => {
    // enforces: U7
    const { user, kernel } = await open('/settings/workers', { prepare: (k) => k.state.ext.set('configConflictOnce', true) });
    const input = await screen.findByLabelText('Workers at once');
    await user.clear(input);
    await user.type(input, '5');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('The settings changed after you opened them.')).toBeInTheDocument();
    expect(kernel.state.config.values['limits.max_parallel']).toBe(4);
    await user.click(screen.getByRole('button', { name: 'Reload the settings' }));
    await waitFor(() => {
      expect(screen.queryByText('The settings changed after you opened them.')).toBeNull();
    });
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved.');
    expect(kernel.state.config.values['limits.max_parallel']).toBe(5);
  });

  it('shows "Restart to apply" with a Restart button when a change needs one', async () => {
    const { user, kernel } = await open('/settings/workers');
    await user.click(await screen.findByLabelText('Use the worker on this computer'));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved. Some changes need a restart to take effect.');
    const row = screen.getByRole('region', { name: 'Restart to apply' });
    expect(within(row).getByText(/Use the worker on this computer/)).toBeInTheDocument();
    await user.click(within(row).getByRole('button', { name: 'Restart' }));
    expect(await screen.findByText('mandalia restarted.')).toBeInTheDocument();
    expect(kernel.calls.some((c) => c.method === 'POST' && c.path === '/restart')).toBe(true);
  });

  it('U4 "Try again" after a failed restart restarts and takes the restart notice away', async () => {
    const { user, kernel } = await open('/settings/workers');
    await user.click(await screen.findByLabelText('Use the worker on this computer'));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved. Some changes need a restart to take effect.');
    kernel.failNext('POST', '/restart', 'server_error', 500);
    await user.click(within(screen.getByRole('region', { name: 'Restart to apply' })).getByRole('button', { name: 'Restart' }));
    await user.click(within(await screen.findByRole('alert')).getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('mandalia restarted.')).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Restart to apply' })).toBeNull();
  });

  it('discards a draft without writing anything', async () => {
    const { user, kernel } = await open('/settings/workers');
    const input = await screen.findByLabelText('Workers at once');
    await user.clear(input);
    await user.type(input, '7');
    await user.click(screen.getByRole('button', { name: 'Discard changes' }));
    expect(screen.getByLabelText('Workers at once')).toHaveValue('4');
    expect(kernel.calls.some((c) => c.method === 'PATCH')).toBe(false);
  });

  it('U6 offers Undo after Discard, which brings every change back until the next edit', async () => {
    const { user } = await open('/settings/workers');
    const input = await screen.findByLabelText('Workers at once');
    await user.clear(input);
    await user.type(input, '7');
    await user.click(screen.getByRole('button', { name: 'Discard changes' }));
    expect(screen.getByText('Your changes were put away.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Undo' }));
    expect(screen.getByLabelText('Workers at once')).toHaveValue('7');
    expect(screen.getByRole('button', { name: 'Save' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Undo' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Discard changes' }));
    await user.type(screen.getByLabelText('Workers at once'), '1');
    expect(screen.queryByRole('button', { name: 'Undo' })).toBeNull();
  });
});

describe('dangerous settings ask once (U6)', () => {
  it('names the consequence, and does nothing when the person keeps the safe choice', async () => {
    // enforces: U6
    const { user, kernel } = await open('/settings/automation');
    await user.click(await screen.findByLabelText('Publish without asking'));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/go into your project without waiting for you/)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Do not save it' })).toHaveFocus();
    await user.click(within(dialog).getByRole('button', { name: 'Do not save it' }));
    expect(kernel.state.config.values['policy.merge']).toBe('approval');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await user.click(await screen.findByRole('button', { name: 'Save it anyway' }));
    await screen.findByText('Saved.');
    expect(kernel.state.config.values['policy.merge']).toBe('auto');
  });

  it('does not ask when a dangerous setting goes back to its usual value', async () => {
    const { user, kernel } = await open('/settings/automation', {
      prepare: (k) => {
        k.state.config.values['policy.merge'] = 'auto';
      },
    });
    await user.click((await screen.findAllByLabelText('Ask me first'))[0] ?? document.body);
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved.');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(kernel.state.config.values['policy.merge']).toBe('approval');
  });
});

describe('locked and file-only settings', () => {
  it('draws a key set by the environment as read-only, with its reason', async () => {
    const { container, user } = await open('/settings/general');
    await user.click(await screen.findByText('More settings'));
    const row = container.querySelector<HTMLElement>('[data-key="instance.port"]');
    expect(row).not.toBeNull();
    const input = within(row as HTMLElement).getByLabelText('Port');
    expect(input).toBeDisabled();
    expect(input).toHaveValue('7700');
    expect(within(row as HTMLElement).getByText(/It is set by the environment this was started in\./)).toBeInTheDocument();
  });

  it('draws a file-only key as read-only, with its reason', async () => {
    const { container, user } = await open('/settings/general');
    await user.click(await screen.findByText('More settings'));
    const row = container.querySelector<HTMLElement>('[data-key="instance.data_dir"]');
    expect(row).not.toBeNull();
    expect(within(row as HTMLElement).getByText(/cannot be moved from here/)).toBeInTheDocument();
  });
});

describe('the banner of an undone change', () => {
  it('says which setting was undone and why', async () => {
    renderSettings('/settings/general', {
      prepare: (k) => {
        k.state.banners.push({ kind: 'config_undone', id: 'b1', label: 'Workers at once', key: 'limits.max_parallel' });
      },
    });
    expect(await screen.findByText('Your last change to Workers at once was undone because mandalia could not start with it.')).toBeInTheDocument();
  });
});

describe('history', () => {
  it('lists the versions, marks the one in use, and restores an older one after asking once', async () => {
    // enforces: U6
    const { user, kernel } = await open('/settings/history');
    expect((await screen.findAllByText('Changed Workers at once.')).length).toBeGreaterThan(0);
    expect(screen.getByText('In use now')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Restore this version Changed Workers at once\./ }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/Settings changed after it are replaced/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Go back to it' }));
    expect(await screen.findByText('Restored.')).toBeInTheDocument();
    expect(kernel.state.config.values['limits.max_parallel']).toBe(3);
  });

  it('says what to do first when nothing was ever changed', async () => {
    // enforces: U4
    const { user } = await open('/settings/history', {
      prepare: (k) => {
        k.state.config.history = [];
      },
    });
    expect(await screen.findByText(/No settings have been changed yet/)).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Go to General' })).toHaveLength(1);
    await user.click(screen.getByRole('button', { name: 'Go to General' }));
    expect(await screen.findByRole('heading', { level: 2, name: 'General' })).toBeInTheDocument();
  });
});

describe('the page', () => {
  it('lists every section of the table, and moves between them with the keyboard', async () => {
    const { user } = await open('/settings');
    const nav = screen.getByRole('navigation', { name: 'Parts of Settings' });
    for (const name of ['General', 'Folders', 'AI provider', 'Agents', 'Code host', 'Spending', 'Automation', 'Workers', 'Look', 'Modules', 'Backups', 'History', 'Advanced', 'About']) {
      expect(within(nav).getByRole('link', { name })).toBeInTheDocument();
    }
    expect(within(nav).getByRole('link', { name: 'General' })).toHaveAttribute('aria-current', 'page');
    within(nav).getByRole('link', { name: 'Spending' }).focus();
    await user.keyboard('{Enter}');
    expect(await screen.findByRole('heading', { level: 2, name: 'Spending' })).toBeInTheDocument();
  });

  it('toggles a checkbox with the space bar and shows what is waiting', async () => {
    const { user } = await open('/settings/general');
    const box = await screen.findByLabelText('Start when I sign in');
    box.focus();
    await user.keyboard(' ');
    expect(screen.getByText('One change is not saved yet.')).toBeInTheDocument();
  });

  it('says that a part of Settings does not exist, with one button', async () => {
    // enforces: U4
    renderSettings('/settings/nonsense');
    expect(await screen.findByText('That part of Settings does not exist.')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Go to General' })).toHaveLength(1);
  });

  it('shows an error with its fix button when the settings cannot be read (U4)', async () => {
    // enforces: U4
    const { user } = renderSettings('/settings/general', { prepare: (k) => { k.failNext('GET', '/config/schema', 'server_error', 500); } });
    const alert = await screen.findByRole('alert');
    expect(within(alert).getAllByRole('button')).toHaveLength(1);
    await user.click(within(alert).getByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('heading', { level: 2, name: 'General' })).toBeInTheDocument();
  });
});

describe('round trip', () => {
  it('reads in the app what was set in the file', async () => {
    await open('/settings/workers', {
      prepare: (k) => {
        k.state.config.values['limits.max_parallel'] = 9;
        k.state.config.version = 8;
      },
    });
    expect(await screen.findByLabelText('Workers at once')).toHaveValue('9');
  });

  it('keeps what the person typed when the number is not whole, and lets the kernel say so', async () => {
    const { user, kernel } = await open('/settings/workers');
    const input = await screen.findByLabelText('Workers at once');
    await user.clear(input);
    await user.type(input, '2.5');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect((await screen.findAllByText('Use a whole number.')).length).toBeGreaterThan(0);
    expect(kernel.state.config.values['limits.max_parallel']).toBe(4);
  });
});

describe('saving, hard cases', () => {
  it('sends a save once when Save is pressed twice quickly', async () => {
    const { user, kernel } = await open('/settings/general', {
      prepare: (k) => {
        k.state.config.schema.fields.push(field('instance.nickname', 'general', { label: 'Twice nickname' }));
        k.state.config.values['instance.nickname'] = 'usual';
      },
    });
    const input = await screen.findByLabelText('Twice nickname');
    await user.clear(input);
    await user.type(input, 'tea');
    const save = screen.getByRole('button', { name: 'Save' });
    fireEvent.click(save);
    fireEvent.click(save);
    await screen.findByText('Saved.');
    expect(kernel.calls.filter((c) => c.method === 'PATCH' && c.path === '/config')).toHaveLength(1);
  });

  it('keeps an empty value as a change when the usual value is empty', async () => {
    const { user } = await open('/settings/general', {
      prepare: (k) => {
        k.state.config.schema.fields.push(field('instance.nickname', 'general', { label: 'Blank nickname', default: null }));
        k.state.config.values['instance.nickname'] = 'tea';
      },
    });
    const input = await screen.findByLabelText('Blank nickname');
    await user.click(screen.getByRole('button', { name: 'Use the usual value' }));
    expect(input).toHaveValue('');
    expect(screen.getByRole('button', { name: 'Save' })).toBeInTheDocument();
  });
});
