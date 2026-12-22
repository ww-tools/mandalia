// enforces: U4, U5 (choices are buttons with the recommended one marked), U6 (removing names what is lost and asks once),
// spec 10 section 1 and rule 5: secrets are typed into masked fields, sent once, never sent back and never kept in the page.
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderSetup, h1 } from './test-harness.tsx';

const CANARY = 'sk-canary-7f3a91';

describe('AI provider', () => {
  it('shows practice mode as always on, the options as buttons with the recommended one marked, and Skip for now', async () => {
    renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    expect(screen.getByText('Practice mode')).toBeInTheDocument();
    expect(screen.getByText('Always on. It calls no AI and costs nothing. It is how mandalia tests itself.')).toBeInTheDocument();
    const api = screen.getByRole('button', { name: /^API key/ });
    expect(api).toHaveAttribute('aria-pressed', 'false');
    expect(api.parentElement).toHaveTextContent('Recommended');
    expect(screen.getByRole('button', { name: /^Subscription login/ }).parentElement).not.toHaveTextContent('Recommended');
    expect(screen.getByRole('button', { name: 'Skip for now' })).toBeInTheDocument();
    expect(screen.getByText('A login through a cloud service is not offered in this version.')).toBeInTheDocument();
  });

  it('takes a key in a masked field, tests it, stores it, and never keeps it in the page', async () => {
    const { user, wizard, container } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: /^API key/ }));
    expect(screen.getByLabelText('Name for this account')).toHaveValue('main');
    const secret = screen.getByLabelText('API key');
    expect(secret).toHaveAttribute('type', 'password');
    expect(secret).toHaveAttribute('autocomplete', 'off');
    await user.type(secret, CANARY);
    await user.click(screen.getByRole('button', { name: 'Check and connect' }));
    const list = await screen.findByRole('list', { name: 'AI provider' });
    expect(await within(list).findByText('API key (main)')).toBeInTheDocument();
    expect(within(list).getByText(/Accepted by the provider as you@example.com\. It can use 2 of its models\. Key fingerprint ab12cd34\./)).toBeInTheDocument();
    // the secret went to the server once, in one request, and appears nowhere in the page or in what came back
    expect(wizard.calls.filter((c) => c.body.includes(CANARY))).toHaveLength(1);
    expect(container.ownerDocument.body.innerHTML).not.toContain(CANARY);
    expect(wizard.everythingSent()).not.toContain(CANARY);
    expect(document.querySelector('input[type="password"]')).toBeNull();
    expect(screen.getByText('Accepted by the provider as you@example.com.')).toHaveAttribute('role', 'status');
  });

  it('says what the provider refused, clears the field, and stores nothing', async () => {
    const { user, wizard, container } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: /^API key/ }));
    await user.type(screen.getByLabelText('API key'), `bad-${CANARY}`);
    await user.click(screen.getByRole('button', { name: 'Check and connect' }));
    expect(await screen.findByText('The provider did not accept that key. Check it and paste it again.')).toBeInTheDocument();
    expect(screen.getByLabelText('API key')).toHaveValue('');
    expect(container.ownerDocument.body.innerHTML).not.toContain(CANARY);
    expect(wizard.snapshot().credentials).toEqual([]);
    expect(wizard.snapshot().state.answers.runtime_account).toEqual([]);
  });

  it.each([
    ['nomodel', 'That key works, but it cannot use any model. Nothing was saved.'],
    ['offline', 'The AI provider could not be reached. Check your internet connection. Nothing was saved.'],
  ])('says which of the three ways a key failed (%s) and stores nothing', async (key, sentence) => {
    const { user, wizard } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: /^API key/ }));
    await user.type(screen.getByLabelText('API key'), `${key}{Enter}`);
    expect(await screen.findByText(sentence)).toBeInTheDocument();
    expect(wizard.snapshot().credentials).toEqual([]);
  });

  it('asks for the terms first, unticked, with their link, and says to sign in later where setup cannot', async () => {
    const { user } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: /^Subscription login/ }));
    expect(screen.getByText(/covered by the provider's own terms/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Read the terms of the company that runs it' })).toHaveAttribute('href', 'https://example.com/terms');
    const agree = screen.getByLabelText('I have read the terms and I agree.');
    expect(agree).not.toBeChecked();
    expect(screen.getByText('Agree to the terms to go on.')).toBeInTheDocument();
    await user.click(agree);
    expect(screen.getByText('You can sign in after setup, in Settings, under AI provider.')).toBeInTheDocument();
    expect(document.querySelector('input[type="password"]')).toBeNull();
  });

  it('installs the program and signs in where setup offers it, and shows the models as not checked', async () => {
    const { user, wizard, container } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'], ai: true });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: /^Subscription login/ }));
    await user.click(screen.getByLabelText('I have read the terms and I agree.'));
    await user.click(screen.getByRole('button', { name: 'Install it' }));
    await user.click(await screen.findByRole('button', { name: 'Start signing in' }, { timeout: 4000 }));
    await user.type(await screen.findByLabelText('Code from the sign-in page', undefined, { timeout: 4000 }), `${CANARY}{Enter}`);
    expect(await screen.findByText('You are signed in.', undefined, { timeout: 4000 })).toBeInTheDocument();
    expect(screen.getByText('Signed in with your subscription.')).toBeInTheDocument();
    expect(screen.getByText('Not checked: a subscription cannot list its models.')).toBeInTheDocument();
    expect(wizard.calls.filter((c) => c.body.includes(CANARY))).toHaveLength(1);
    expect(container.ownerDocument.body.innerHTML).not.toContain(CANARY);
  });

  it('names what is lost before removing an account, with the safe choice first and focused', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: /^API key/ }));
    await user.type(screen.getByLabelText('API key'), CANARY);
    await user.click(screen.getByRole('button', { name: 'Check and connect' }));
    await screen.findByText('API key (main)');
    await user.click(screen.getByRole('button', { name: 'Remove main' }));
    const dialog = await screen.findByRole('dialog', { name: 'Remove main?' });
    expect(within(dialog).getByText(/Its key is deleted from this computer\. To stop it working everywhere, cancel it with the provider: the provider's console/)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Keep it' })).toHaveFocus();
    await user.click(within(dialog).getByRole('button', { name: 'Keep it' }));
    expect(screen.getByText('API key (main)')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Remove main' }));
    await user.click(await screen.findByRole('button', { name: 'Remove it' }));
    await user.click(await screen.findByRole('button', { name: 'Add an AI provider' }).catch(() => screen.getByRole('heading', { name: 'Add an AI provider' })));
    expect(screen.queryByText('API key (main)')).toBeNull();
    expect(wizard.snapshot().credentials).toEqual([]);
  });

  it('commits with "Save and continue", which names what it does, and goes on to the code host', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: 'Save and continue' }));
    await h1('Code host');
    expect(wizard.snapshot().state.steps.find((s) => s.id === 'runtime')?.status).toBe('done');
  });
});

describe('Code host', () => {
  it('says that this computer alone is always on, and offers to add a code host', async () => {
    const { user } = renderSetup({ at: '/setup/forge', done: ['folders', 'preflight', 'dependencies', 'instance', 'runtime'] });
    await h1('Code host');
    expect(screen.getByText('On this computer only')).toBeInTheDocument();
    expect(screen.getByText('Always on. Your projects stay on this computer.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /^Access token/ }));
    expect(screen.getByLabelText('Access token', { selector: 'input' })).toHaveAttribute('type', 'password');
  });

  it('can be skipped, and the skipped page is then passed over', async () => {
    const { user } = renderSetup({ at: '/setup/forge', done: ['folders', 'preflight', 'dependencies', 'instance', 'runtime'] });
    await h1('Code host');
    await user.click(screen.getByRole('button', { name: 'Skip for now' }));
    await h1('Options');
  });
});

describe('A second subscription', () => {
  it('is given a name of its own, so that it does not take the place of the first', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'], ai: true });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: /^Subscription login/ }));
    await user.click(screen.getByLabelText('I have read the terms and I agree.'));
    await user.click(screen.getByRole('button', { name: 'Install it' }));
    await user.click(await screen.findByRole('button', { name: 'Start signing in' }, { timeout: 4000 }));
    await user.type(await screen.findByLabelText('Code from the sign-in page', undefined, { timeout: 4000 }), 'a-code{Enter}');
    await user.click(await screen.findByRole('button', { name: 'Sign in to another account' }, { timeout: 4000 }));
    await screen.findByLabelText('Code from the sign-in page', undefined, { timeout: 4000 });
    const started = wizard.calls.filter((c) => c.body.includes('"account"') && c.body.includes('"option"')).map((c) => (JSON.parse(c.body) as { account: string }).account);
    expect(started).toEqual(['main', 'main-2']);
  });
});
