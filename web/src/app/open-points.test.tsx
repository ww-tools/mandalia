// The small open points of the pages: the keyboard is never dropped, a plan is never replaced without a word, the
// question's own answer, a way on beside every failure, secrets and words that must or must not be kept.
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { renderApp } from '../test/render.tsx';
import type { AppHarness } from '../test/render.tsx';
import { held } from '../test/failing.ts';
import { renderSettings } from '../views/settings/testkit.tsx';

const BOX = 'What should be made next?';
const FIRST = 'Add a dark mode switch to the settings page';
const SECOND = 'Show the opening hours on the contact page';
const CANARY = 'ghp-canary-55b2e1';

async function home(at = '/'): Promise<AppHarness> {
  const h = renderApp({ at });
  await screen.findByRole('region', { name: 'Needs you' });
  await screen.findByRole('list', { name: 'Asked' });
  return h;
}

async function ask(h: AppHarness, text: string): Promise<void> {
  const box = screen.getByRole('textbox', { name: BOX });
  await h.user.clear(box);
  await h.user.type(box, `${text}{Enter}`);
}

const posts = (h: AppHarness, path: string): number => h.kernel.calls.filter((c) => c.method === 'POST' && c.path === path).length;

describe('a button whose action is on the way', () => {
  it('u4: keeps the keyboard, says it is off and ignores a second press', async () => {
    const h = renderApp({ at: '/projects/my-site' });
    await screen.findByRole('heading', { name: 'Checks' });
    await h.user.type(screen.getByLabelText('File with notes the workers read before every request'), 'docs/notes');
    const call = vi.spyOn(h.client, 'call');
    held(h.client, 'POST /projects/{id}/manifest');
    const save = screen.getByRole('button', { name: 'Save as a request' });
    save.focus();
    await h.user.keyboard('{Enter}{Enter}');
    expect(save).toHaveFocus();
    expect(save).toHaveAttribute('aria-disabled', 'true');
    expect(call.mock.calls.filter((c) => c[0] === 'POST /projects/{id}/manifest')).toHaveLength(1);
  });

  it('u4: keeps the keyboard on a schedule that is being run', async () => {
    const h = renderApp({ at: '/advanced/schedules' });
    const run = (await screen.findAllByRole('button', { name: /^Run .* now$/ }))[0] ?? document.body;
    held(h.client, 'POST /schedules/{id}/run');
    run.focus();
    await h.user.keyboard('{Enter}');
    expect(run).toHaveFocus();
    expect(run).toHaveAttribute('aria-disabled', 'true');
  });
});

describe('a plan that is still in the box', () => {
  it('u6: is not replaced without a word: keeping it sends nothing and keeps the new words', async () => {
    const h = await home();
    await ask(h, FIRST);
    await screen.findByRole('button', { name: 'Start' });
    await ask(h, SECOND);
    const dialog = await screen.findByRole('dialog');
    expect(dialog).toHaveTextContent('throws it away');
    await h.user.click(within(dialog).getByRole('button', { name: 'Keep the plan' }));
    expect(posts(h, '/drafts')).toBe(1);
    expect(screen.getByRole('textbox', { name: BOX })).toHaveValue(SECOND);
    expect(screen.getByRole('button', { name: 'Start' })).toBeInTheDocument();
  });

  it('u6: is replaced when the person says so, and the old draft is dropped', async () => {
    const h = await home();
    await ask(h, FIRST);
    await screen.findByRole('button', { name: 'Start' });
    await ask(h, SECOND);
    await h.user.click(await screen.findByRole('button', { name: 'Write the new one' }));
    expect(await screen.findByRole('heading', { level: 3, name: /^Show the opening hours/ })).toBeInTheDocument();
    await waitFor(() => {
      expect([...h.kernel.state.drafts.values()].map((d) => d.text)).toEqual([SECOND]);
    });
  });

  it('u6: stays when the new one could not be written', async () => {
    const h = await home();
    await ask(h, FIRST);
    await screen.findByRole('button', { name: 'Start' });
    h.kernel.failNext('POST', '/drafts', 'server_error', 500);
    await ask(h, SECOND);
    await h.user.click(await screen.findByRole('button', { name: 'Write the new one' }));
    await screen.findByRole('alert');
    expect(screen.getByRole('heading', { level: 3, name: /^Add a dark mode/ })).toBeInTheDocument();
    expect(h.kernel.state.drafts.size).toBe(1);
  });
});

describe('"Something else"', () => {
  it('u5: opens the box for the person’s own sentence, which answers the question', async () => {
    const h = await home();
    await ask(h, 'Make it nicer');
    const group = await screen.findByRole('group', { name: 'What should be better about it?' });
    expect(within(group).getAllByRole('button', { name: 'Something else' })).toHaveLength(1);
    await h.user.click(within(group).getByRole('button', { name: 'Something else' }));
    const box = screen.getByRole('textbox', { name: 'Your answer to: What should be better about it?' });
    expect(box).toHaveFocus();
    expect(box).toHaveValue('');
    expect(posts(h, '/drafts') + h.kernel.calls.filter((c) => c.path.endsWith('/revise')).length).toBe(1);
    await h.user.type(box, 'the buttons are too small{Enter}');
    await screen.findByRole('button', { name: 'Start' });
    const revise = h.kernel.calls.find((c) => c.path.endsWith('/revise'));
    expect(revise?.body).toEqual({ text: 'Make it nicer What should be better about it? the buttons are too small' });
  });
});

describe('words between sending and the answer', () => {
  it('u6: survive a reload', async () => {
    const first = await home();
    held(first.client, 'POST /drafts');
    await ask(first, FIRST);
    first.unmount();
    await home();
    expect(screen.getByRole('textbox', { name: BOX })).toHaveValue(FIRST);
  });

  it('u6: survive a reload while an answer to the question is on its way', async () => {
    const first = await home();
    await ask(first, 'Make it nicer');
    await first.user.click(await screen.findByRole('button', { name: 'Something else' }));
    held(first.client, 'POST /drafts/{id}/revise');
    await first.user.keyboard('the buttons are too small{Enter}');
    first.unmount();
    const second = renderApp({ at: '/' });
    second.kernel.state.drafts = first.kernel.state.drafts;
    expect(await screen.findByRole('textbox', { name: 'Your answer to: What should be better about it?' })).toHaveValue('the buttons are too small');
  });

  it('u6: are forgotten once the answer has come', async () => {
    const first = await home();
    await ask(first, FIRST);
    await screen.findByRole('button', { name: 'Start' });
    first.unmount();
    await home();
    expect(screen.getByRole('textbox', { name: BOX })).toHaveValue('');
  });
});

describe('a failure said in a sentence', () => {
  it('u4: the list of credentials that was not read can be read again', async () => {
    const { user } = renderSettings('/settings/code_host', {
      prepare: (k) => {
        k.failNext('GET', '/secrets', 'server_error', 500);
      },
    });
    await user.click(within(await screen.findByRole('alert')).getByRole('button', { name: 'Try again' }));
    expect(await screen.findByPlaceholderText('Paste it here')).toBeInTheDocument();
  });

  it('u4: a code host that was not added has its way on, back to the empty field', async () => {
    const { user, kernel } = renderSettings('/settings/code_host');
    await user.click(await screen.findByRole('button', { name: 'Connect a code host' }));
    await user.click(await screen.findByRole('button', { name: 'GitHub' }));
    kernel.failNext('POST', '/setup/forge', 'server_error', 500);
    await user.type(screen.getByLabelText('Token'), `${CANARY}{Enter}`);
    const failure = await screen.findByRole('alert');
    // once sent, it is nowhere on the page
    expect(screen.getByLabelText('Token')).toHaveValue('');
    expect(document.body.innerHTML).not.toContain(CANARY);
    await user.click(within(failure).getByRole('button', { name: 'Try again' }));
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.getByLabelText('Token')).toHaveFocus();
  });
});

describe('a secret on its way', () => {
  it('spec 10: the code host token is never in React state or an attribute', async () => {
    const { user } = renderSettings('/settings/code_host');
    await user.click(await screen.findByRole('button', { name: 'Connect a code host' }));
    await user.click(await screen.findByRole('button', { name: 'GitHub' }));
    await user.type(screen.getByLabelText('Token'), CANARY);
    expect(document.body.innerHTML).not.toContain(CANARY);
  });

  it('spec 10: nor is a stored credential being replaced', async () => {
    const { user } = renderSettings('/settings/code_host');
    await user.type(await screen.findByPlaceholderText('Paste it here'), CANARY);
    expect(document.body.innerHTML).not.toContain(CANARY);
  });
});

describe('words the person has not sent', () => {
  async function keptPlan(): Promise<AppHarness> {
    const h = await home();
    await ask(h, FIRST);
    await screen.findByRole('button', { name: 'Start' });
    await ask(h, SECOND);
    await h.user.click(await screen.findByRole('button', { name: 'Keep the plan' }));
    return h;
  }

  it('u6: stay in the box when the kept plan is started', async () => {
    const h = await keptPlan();
    await h.user.click(screen.getByRole('button', { name: 'Start' }));
    await screen.findByText(/^Added to the board/);
    expect(screen.getByRole('textbox', { name: BOX })).toHaveValue(SECOND);
  });

  it('u6: stay when the kept plan is started after the new one could not be written', async () => {
    const h = await home();
    await ask(h, FIRST);
    await screen.findByRole('button', { name: 'Start' });
    h.kernel.failNext('POST', '/drafts', 'server_error', 500);
    await ask(h, SECOND);
    await h.user.click(await screen.findByRole('button', { name: 'Write the new one' }));
    await screen.findByRole('alert');
    await h.user.click(screen.getByRole('button', { name: 'Start' }));
    await screen.findByText(/^Added to the board/);
    expect(screen.getByRole('textbox', { name: BOX })).toHaveValue(SECOND);
  });

  it('u6: come back when changing the kept plan is given up', async () => {
    const h = await keptPlan();
    await h.user.click(screen.getByRole('button', { name: 'Change something' }));
    await h.user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.getByRole('textbox', { name: BOX })).toHaveValue(SECOND);
  });

  it('u6: typed while an answer is on its way are not replaced when it arrives', async () => {
    const h = await home();
    await ask(h, 'Make it nicer');
    await h.user.click(await screen.findByRole('button', { name: 'Something else' }));
    const real = h.client.call.bind(h.client);
    let release: () => void = () => undefined;
    const gate = new Promise<void>((done) => {
      release = done;
    });
    vi.spyOn(h.client, 'call').mockImplementation(async (...args: Parameters<typeof real>) => {
      if (args[0] === 'POST /drafts/{id}/revise') await gate;
      return real(...args);
    });
    await h.user.keyboard('the buttons are too small{Enter}');
    const box = screen.getByRole('textbox', { name: BOX });
    await h.user.clear(box);
    await h.user.type(box, SECOND);
    release();
    await screen.findByRole('button', { name: 'Start' });
    expect(box).toHaveValue(SECOND);
  });

  it('u6: a change the kernel never got is not taken for taken because the plan ends the same way', async () => {
    const first = await home();
    await ask(first, FIRST);
    await first.user.click(await screen.findByRole('button', { name: 'Change something' }));
    held(first.client, 'POST /drafts/{id}/revise');
    const change = screen.getByRole('textbox', { name: 'What should be different?' });
    await first.user.clear(change);
    await first.user.type(change, 'settings page{Enter}');
    first.unmount();
    const second = renderApp({ at: '/' });
    second.kernel.state.drafts = first.kernel.state.drafts;
    expect(await screen.findByRole('textbox', { name: 'What should be different?' })).toHaveValue('settings page');
  });
});

describe('the recommended answer', () => {
  it('u5: stays marked when it is the person’s own sentence', async () => {
    const h = renderApp({ at: '/' });
    h.kernel.state.drafts.set('DR-9', {
      id: 'DR-9',
      project: 'my-site',
      text: 'Add a tag page',
      created_at: new Date().toISOString(),
      state: 'question',
      questions: [{ id: 'DR-9.0', text: 'Which tags?', options: [{ id: '0', label: 'All of them' }, { id: '1', label: 'Something else' }], recommended: '1' }],
    });
    window.sessionStorage.setItem('mandalia.draft', 'DR-9');
    h.unmount();
    const again = renderApp({ at: '/' });
    again.kernel.state.drafts = h.kernel.state.drafts;
    const group = await screen.findByRole('group', { name: 'Which tags?' });
    expect(within(group).getByRole('button', { name: 'Something else' }).closest('.ui-choice__option')).toHaveTextContent(/recommended/i);
  });
});

describe('a button that says Close', () => {
  it('u4: closes the sentence and sends nothing again', async () => {
    const { user, kernel } = renderSettings('/settings/code_host');
    await user.click(await screen.findByRole('button', { name: 'Connect a code host' }));
    await user.click(await screen.findByRole('button', { name: 'GitHub' }));
    kernel.failNext('POST', '/setup/forge', 'not_available_yet', 409);
    await user.type(screen.getByLabelText('Token'), `${CANARY}{Enter}`);
    await user.click(within(await screen.findByRole('alert')).getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('alert')).toBeNull();
    expect(kernel.calls.filter((c) => c.path === '/setup/forge')).toHaveLength(1);
  });
});
