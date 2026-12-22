// enforces: U2, U4, U5 and spec 10 section 3.4: the AI connection in Settings, each state of a key, of installing the
// vendor's program and of its sign-in. Nothing typed into a secret field stays anywhere in the page.
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { AccountState } from '../../api/types.ts';
import type { MockKernel } from '../../api/mock/kernel.ts';
import { CATALOGUE_FORGE } from '../../api/mock/handlers/setup.ts';
import { renderSettings } from './testkit.tsx';

const CANARY = 'canary-5d1e88';
const soon = { timeout: 5000 };

async function start(prepare: (kernel: MockKernel) => void = () => undefined) {
  const h = renderSettings('/settings/ai_provider', { prepare });
  await h.user.click(await screen.findByRole('button', { name: 'Add another account' }));
  const dialog = await screen.findByRole('dialog');
  return { ...h, dialog: within(dialog) };
}

function noProgram(kernel: MockKernel): void {
  kernel.state.setup.programs = [{ name: 'claude-code', version: '2.1.352', size_bytes: 240_000_000, state: 'not_installed' }];
}

async function subscription(h: Awaited<ReturnType<typeof start>>): Promise<void> {
  await h.user.click(await h.dialog.findByRole('button', { name: "The provider's subscription" }));
  await h.user.click(h.dialog.getByLabelText('I have read the terms and I agree.'));
}

async function toCode(h: Awaited<ReturnType<typeof start>>): Promise<HTMLElement> {
  await subscription(h);
  await h.user.click(h.dialog.getByRole('button', { name: 'Start signing in' }));
  return h.dialog.findByLabelText('Code from the sign-in page', undefined, soon);
}

/** A key's company has terms too, so they are agreed to before the field opens. */
async function apiKey(h: Awaited<ReturnType<typeof start>>): Promise<void> {
  await h.user.click(await h.dialog.findByRole('button', { name: "The provider's metered API" }));
  await h.user.click(h.dialog.getByLabelText('I have read the terms and I agree.'));
}

describe('A key', () => {
  it.each([
    ['bad', 'That key is wrong. Copy the whole key and try again. Nothing was saved.'],
    ['nomodel', 'That key works, but it cannot use any model. Nothing was saved.'],
    ['offline', 'The AI provider could not be reached. Check your internet connection. Nothing was saved.'],
  ])('that fails (%s) is answered in its own words, stored nowhere and emptied from the field', async (part, sentence) => {
    const h = await start();
    await apiKey(h);
    await h.user.type(h.dialog.getByLabelText('API key'), `${part}-${CANARY}{Enter}`);
    expect(await h.dialog.findByText(sentence)).toBeInTheDocument();
    expect(h.dialog.getByLabelText('API key')).toHaveValue('');
    expect(h.kernel.state.setup.accounts).toHaveLength(1);
    expect(document.body.innerHTML).not.toContain(CANARY);
  });

  it('that is left empty is asked for', async () => {
    const h = await start();
    await apiKey(h);
    await h.user.click(h.dialog.getByRole('button', { name: 'Check and connect' }));
    expect(h.dialog.getByText('Paste the key first.')).toBeInTheDocument();
  });

  it('does not offer practice mode, which needs nothing', async () => {
    const h = await start();
    await h.dialog.findByRole('button', { name: "The provider's metered API" });
    expect(h.dialog.queryByRole('button', { name: 'Practice mode' })).toBeNull();
  });
});

describe('The program', () => {
  it('is offered with its size, shows its progress, and then offers the sign-in', async () => {
    const h = await start(noProgram);
    await subscription(h);
    expect(h.dialog.getByText('claude-code must be put on this computer first. It is 240 MB.')).toBeInTheDocument();
    expect(h.dialog.queryByRole('button', { name: 'Start signing in' })).toBeNull();
    await h.user.click(h.dialog.getByRole('button', { name: 'Install it' }));
    expect(await h.dialog.findByRole('progressbar', { name: 'Installing claude-code.' })).toBeInTheDocument();
    expect(await h.dialog.findByRole('button', { name: 'Start signing in' }, soon)).toBeInTheDocument();
  });

  it('says why it was not installed, with Try again', async () => {
    const h = await start((k) => {
      noProgram(k);
      k.state.ext.set('scenario:programInstallFails', true);
    });
    await subscription(h);
    await h.user.click(h.dialog.getByRole('button', { name: 'Install it' }));
    expect(await h.dialog.findByText('claude-code was not installed. The copy that arrived was not the right one.', undefined, soon)).toBeInTheDocument();
    expect(h.dialog.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });

  it('cannot be installed where this release names no checked copy', async () => {
    const h = await start((k) => {
      k.state.setup.programs = [{ name: 'claude-code', version: '2.1.352', state: 'unnamed' }];
    });
    await subscription(h);
    expect(h.dialog.getByText('This version of mandalia does not name a checked copy of claude-code yet, so it cannot install it.')).toBeInTheDocument();
    expect(h.dialog.queryByRole('button', { name: 'Install it' })).toBeNull();
  });
});

describe('Signing in', () => {
  it('links to the vendor, takes the code once, empties the field and ends signed in', async () => {
    const h = await start();
    const code = await toCode(h);
    expect(h.dialog.getByRole('link', { name: 'Open the sign-in page' })).toHaveAttribute('href', 'https://example.com/sign-in');
    await h.user.type(code, `${CANARY}{Enter}`);
    expect(document.body.innerHTML).not.toContain(CANARY);
    expect(await h.dialog.findByText('You are signed in.', undefined, soon)).toBeInTheDocument();
    expect(await screen.findByText('Not checked: a subscription cannot list its models.')).toBeInTheDocument();
    expect(h.kernel.state.setup.accounts).toHaveLength(2);
  });

  it.each([
    ['slow', 'Signing in took too long, so it was stopped. You can start again.'],
    ['bad', 'Signing in did not work. The page did not accept that code.'],
  ])('that ends badly (%s) says so and can start again', async (code, sentence) => {
    const h = await start();
    await h.user.type(await toCode(h), `${code}{Enter}`);
    expect(await h.dialog.findByText(sentence, undefined, soon)).toBeInTheDocument();
    expect(h.dialog.getByRole('button', { name: 'Start signing in' })).toBeInTheDocument();
  });

  it('can be cancelled', async () => {
    const h = await start();
    await toCode(h);
    await h.user.click(h.dialog.getByRole('button', { name: 'Cancel signing in' }));
    expect(await h.dialog.findByText('Signing in was cancelled.')).toBeInTheDocument();
  });

  it.each<[AccountState['standing'], RegExp]>([
    [{ state: 'refused', reason: 'It was signed out elsewhere.' }, /The company refused this sign-in\. Work that needs it is waiting\. It was signed out elsewhere\./],
    [{ state: 'ending', ends_at: '2026-12-30T10:00:00.000Z' }, /This sign-in ends soon, on /],
  ])('%o on an account is said, and that account can be signed in again', async (standing, sentence) => {
    const { user, kernel } = renderSettings('/settings/ai_provider', {
      prepare: (k) => {
        k.state.setup.accounts = k.state.setup.accounts.map((a) => ({ ...a, option: 'claude-code.subscription', mode: 'subscription', standing }));
      },
    });
    expect(await screen.findByText(sentence)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Sign in again' }));
    const dialog = within(await screen.findByRole('dialog'));
    await user.click(await dialog.findByLabelText('I have read the terms and I agree.'));
    await user.click(dialog.getByRole('button', { name: 'Start signing in' }));
    await dialog.findByLabelText('Code from the sign-in page', undefined, soon);
    expect(kernel.state.setup.sign_ins.map((s) => s.account)).toEqual(['main']);
  });
});

describe('When the kernel does not answer for a moment', () => {
  it('keeps the dialog and carries on with the sign-in', async () => {
    const h = await start();
    await toCode(h);
    h.kernel.failNext('GET', /\/setup$/, 'server_error', 500);
    await new Promise((r) => setTimeout(r, 1500));
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(h.dialog.getByLabelText('Code from the sign-in page')).toBeInTheDocument();
  });
});

describe('A refused key', () => {
  it('is called a key, with what to do', async () => {
    renderSettings('/settings/ai_provider', {
      prepare: (k) => {
        k.state.setup.accounts = k.state.setup.accounts.map((a) => ({ ...a, standing: { state: 'refused', reason: '' } }));
      },
    });
    expect(await screen.findByText(/The company refused this key\..*Change the key below/)).toBeInTheDocument();
  });
});

describe('A code host', () => {
  it('links its terms only to a web address', async () => {
    const h = renderSettings('/settings/code_host');
    const entry = CATALOGUE_FORGE[0];
    if (entry === undefined) throw new Error('no code host in the mock');
    const before = { note: entry.terms_note, link: entry.terms_link };
    entry.terms_note = 'Their terms.';
    entry.terms_link = 'javascript:alert(1)';
    try {
      await h.user.click((await screen.findAllByRole('button', { name: /Connect a code host|Add another account/ }))[0] as HTMLElement);
      await h.user.click(await screen.findByRole('button', { name: 'GitHub' }));
      expect(screen.getByRole('checkbox', { name: 'I have read this and I agree.' })).not.toBeChecked();
      expect(screen.queryByRole('link', { name: 'Read the terms of the company that runs it' })).toBeNull();
    } finally {
      entry.terms_note = before.note;
      entry.terms_link = before.link;
    }
  });
});

describe('The choices', () => {
  it('say what choosing does, not that it is already done', async () => {
    const h = await start();
    expect(await h.dialog.findByText('You paste a key from the company. You pay for what is used.')).toBeInTheDocument();
    expect(h.dialog.getByText('You sign in with a plan you already pay for.')).toBeInTheDocument();
    expect(h.dialog.queryByText(/^Signed in with/)).toBeNull();
  });
});

describe('the first account, by keyboard', () => {
  it('leaves the keyboard on the words that say it was added, not on a button that is gone', async () => {
    const h = renderSettings('/settings/ai_provider', {
      prepare: (kernel) => {
        kernel.state.setup.accounts = [];
      },
    });
    await h.user.click(await screen.findByRole('button', { name: 'Add an AI provider' }));
    const dialog = await screen.findByRole('dialog');
    await h.user.click(await within(dialog).findByRole('button', { name: "The provider's metered API" }));
    await h.user.click(within(dialog).getByLabelText('I have read the terms and I agree.'));
    await h.user.type(within(dialog).getByLabelText('API key'), `${CANARY}{Enter}`);
    await screen.findByRole('list', { name: 'Connected accounts' }, soon);
    expect(document.activeElement).toHaveTextContent('Connected.');
  });
});
