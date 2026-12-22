// enforces: U4 and spec 10 section 3.4: what the AI connection does at its edges, with a kernel that is slow, a page
// that was reloaded and a step that replaces what had the focus.
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { ProgramState, SignInState } from '../api/types.ts';
import { ApiRequestError } from '../api/errors.ts';
import { AiConnect } from './AiConnect.tsx';
import type { AiActions, AiOption, AiState } from './model.ts';

const CANARY = 'canary-9a41c7';
const base = { how: '', recommended: false, unavailable: null, program: 'tool' };
const SUB: AiOption = { ...base, id: 'sub', name: 'Subscription', effect: 'A subscription.', terms: { note: 'Their terms.', link: 'https://example.com/terms' }, signIn: true, keyLabel: '' };
const KEY: AiOption = { ...base, id: 'key', name: 'Key', effect: 'A key.', terms: null, signIn: false, keyLabel: 'API key' };
const installed: ProgramState = { name: 'tool', version: '1', size_bytes: 9_000_000, state: 'installed' };
const waiting: SignInState = { account: 'a', option: 'sub', state: 'waiting', link: 'https://example.com/in' };
const never = (): Promise<never> => new Promise<never>(() => undefined);

function actions(over: Partial<AiActions> = {}): AiActions {
  return { addKey: never, install: never, signIn: never, sendCode: never, cancelSignIn: never, refresh: () => undefined, ...over };
}

function draw(state: AiState, over: Partial<AiActions> = {}, again?: { option: string; account: string }, pollMs = 100_000) {
  const acts = actions(over);
  const element = (s: AiState) => <AiConnect options={[SUB, KEY]} state={s} actions={acts} again={again} onConnected={() => undefined} pollMs={pollMs} />;
  const r = render(element(state));
  return { ...r, user: userEvent.setup(), update: (s: AiState) => r.rerender(element(s)) };
}

const pick = async (user: ReturnType<typeof userEvent.setup>, name: string): Promise<void> => {
  await user.click(screen.getByRole('button', { name }));
  const tick = screen.queryByRole('checkbox');
  if (tick !== null) await user.click(tick);
};

describe('The code', () => {
  it('is emptied from its field before the kernel answers, and kept nowhere', async () => {
    const sendCode = vi.fn(never);
    const { user } = draw({ programs: [installed], signIns: [waiting] }, { sendCode });
    const field = screen.getByLabelText('Code from the sign-in page');
    await user.type(field, `${CANARY}{Enter}`);
    expect(sendCode).toHaveBeenCalledWith('a', CANARY);
    expect(field).toHaveValue('');
    const kept = [document.body.innerHTML, window.location.href, JSON.stringify(window.localStorage), JSON.stringify(window.sessionStorage)];
    expect(kept.join()).not.toContain(CANARY);
  });

  it('can still be cancelled while the code is on its way', async () => {
    const cancelSignIn = vi.fn(never);
    const { user } = draw({ programs: [installed], signIns: [waiting] }, { cancelSignIn });
    await user.type(screen.getByLabelText('Code from the sign-in page'), 'x{Enter}');
    await user.click(screen.getByRole('button', { name: 'Cancel signing in' }));
    expect(cancelSignIn).toHaveBeenCalledWith('a');
  });
});

describe('A page that was reloaded', () => {
  it('shows a sign-in that is going on without asking to agree again', () => {
    draw({ programs: [installed], signIns: [waiting] });
    expect(screen.getByLabelText('Code from the sign-in page')).toBeInTheDocument();
    expect(screen.queryByText('Agree to the terms to go on.')).toBeNull();
    expect(screen.getByRole('checkbox')).not.toBeChecked();
  });

  it('shows how it ended, and starts again only after agreeing', async () => {
    const h = draw({ programs: [installed], signIns: [waiting] });
    h.update({ programs: [installed], signIns: [{ account: 'a', option: 'sub', state: 'timed_out' }] });
    expect(screen.getByText(/took too long/)).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Start signing in' })).toBeNull();
    await h.user.click(screen.getByRole('checkbox'));
    expect(screen.getByRole('button', { name: 'Start signing in' })).toBeInTheDocument();
  });

  it('shows an install that is going on', () => {
    draw({ programs: [{ ...installed, state: 'installing', done_bytes: 1_000_000 }], signIns: [] });
    expect(screen.getByRole('progressbar')).toBeInTheDocument();
  });
});

describe('Focus', () => {
  it('stays in the connection when a step replaces what had it', () => {
    const h = draw({ programs: [installed], signIns: [waiting] });
    screen.getByRole('button', { name: 'Cancel signing in' }).focus();
    h.update({ programs: [installed], signIns: [{ account: 'a', option: 'sub', state: 'done' }] });
    expect(document.activeElement).not.toBe(document.body);
  });
});

describe('Accounts and options', () => {
  it('signs an account in again although an earlier sign-in of it was done', async () => {
    const h = draw({ programs: [installed], signIns: [{ account: 'a', option: 'sub', state: 'done' }] }, {}, { option: 'sub', account: 'a' });
    await h.user.click(screen.getByRole('checkbox'));
    expect(screen.queryByText('You are signed in.')).toBeNull();
    expect(screen.getByRole('button', { name: 'Start signing in' })).toBeInTheDocument();
  });

  it('shows the sign-in that is going on rather than one that ended after it in the list', () => {
    draw({ programs: [installed], signIns: [waiting, { account: 'b', option: 'sub', state: 'done' }] });
    expect(screen.getByLabelText('Code from the sign-in page')).toBeInTheDocument();
  });

  it('offers the program to a key too, without holding the key back', async () => {
    const h = draw({ programs: [{ name: 'tool', version: '1', size_bytes: 9_000_000, state: 'not_installed' }], signIns: [] });
    await pick(h.user, 'Key');
    expect(screen.getByRole('button', { name: 'Install it' })).toBeInTheDocument();
    expect(screen.getByLabelText('API key')).toBeInTheDocument();
  });

  it('does not say terms were read where there is nothing to read them from', async () => {
    const r = render(<AiConnect options={[{ ...SUB, terms: { note: 'A note.', link: null } }]} state={null} actions={actions()} onConnected={() => undefined} />);
    await userEvent.setup().click(screen.getByRole('button', { name: 'Subscription' }));
    expect(screen.getByRole('checkbox', { name: 'I have read this and I agree.' })).not.toBeChecked();
    r.unmount();
  });
});

describe('Looking again', () => {
  it('waits while the last look is still being read', async () => {
    const refresh = vi.fn();
    const h = draw({ programs: [installed], signIns: [waiting], reading: true }, { refresh }, undefined, 5);
    await new Promise((r) => setTimeout(r, 40));
    expect(refresh).not.toHaveBeenCalled();
    h.update({ programs: [installed], signIns: [waiting], reading: false });
    await new Promise((r) => setTimeout(r, 40));
    expect(refresh).toHaveBeenCalled();
  });
});

describe('A failure that is only a sentence', () => {
  it('u4: an install that failed can be asked for again', async () => {
    const install = vi.fn((): Promise<void> => Promise.reject(new Error('The setup program said no.')));
    const h = draw({ programs: [{ name: 'tool', version: '1', size_bytes: 9_000_000, state: 'not_installed' }], signIns: [] }, { install });
    await pick(h.user, 'Key');
    await h.user.click(screen.getByRole('button', { name: 'Install it' }));
    await h.user.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(install).toHaveBeenCalledTimes(2);
  });

  it('u4: after a key, goes back to the empty field', async () => {
    const addKey = vi.fn((): Promise<never> => Promise.reject(new Error('The setup program said no.')));
    const h = draw({ programs: [installed], signIns: [] }, { addKey });
    await pick(h.user, 'Key');
    await h.user.type(screen.getByLabelText('API key'), `${CANARY}{Enter}`);
    await h.user.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.getByLabelText('API key')).toHaveFocus();
    expect(addKey).toHaveBeenCalledTimes(1);
    expect(document.body.innerHTML).not.toContain(CANARY);
  });

  it('u4: "Close" puts the failure away and asks for nothing again', async () => {
    const install = vi.fn((): Promise<void> => Promise.reject(new ApiRequestError(409, { code: 'not_available_yet', message: '' })));
    const h = draw({ programs: [{ name: 'tool', version: '1', size_bytes: 9_000_000, state: 'not_installed' }], signIns: [] }, { install });
    await pick(h.user, 'Key');
    await h.user.click(screen.getByRole('button', { name: 'Install it' }));
    await h.user.click(await screen.findByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('alert')).toBeNull();
    expect(install).toHaveBeenCalledTimes(1);
  });
});
