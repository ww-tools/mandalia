// enforces: U4, U5 (choices are buttons with the recommended one marked), U6 (removing names what is lost and asks once),
// spec 10 section 1 and rule 5: secrets are typed into masked fields, sent once, never sent back and never kept in the page.
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderSetup } from './test-harness.tsx';

const h1 = (name: string | RegExp): Promise<HTMLElement> => screen.findByRole('heading', { level: 1, name });
const CANARY = 'sk-canary-7f3a91';

describe('AI provider', () => {
  it('shows practice mode as always on, the options as buttons with the recommended one marked, and Skip for now', async () => {
    renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    expect(screen.getByText('Practice mode')).toBeInTheDocument();
    expect(screen.getByText('Always on. It calls no AI and costs nothing. It is how mandalia tests itself.')).toBeInTheDocument();
    const api = screen.getByRole('button', { name: /^API key/ });
    expect(api).toHaveAttribute('aria-pressed', 'false');
    expect(api).toHaveTextContent('Recommended');
    expect(screen.getByRole('button', { name: /^Subscription login/ })).not.toHaveTextContent('Recommended');
    expect(screen.getByRole('button', { name: 'Skip for now' })).toBeInTheDocument();
    expect(screen.getByText('Logging in with a vendor command is not offered in this version.')).toBeInTheDocument();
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
    await user.click(screen.getByRole('button', { name: 'Test and save' }));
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
    await user.click(screen.getByRole('button', { name: 'Test and save' }));
    expect(await screen.findByText('The provider did not accept that key. Check it and paste it again.')).toBeInTheDocument();
    expect(screen.getByLabelText('API key')).toHaveValue('');
    expect(container.ownerDocument.body.innerHTML).not.toContain(CANARY);
    expect(wizard.snapshot().credentials).toEqual([]);
    expect(wizard.snapshot().state.answers.runtime_account).toEqual([]);
  });

  it('asks for the terms first, and shows no key field until they are accepted', async () => {
    const { user } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: /^Subscription login/ }));
    expect(screen.getByText(/covered by the provider's own terms/)).toBeInTheDocument();
    expect(screen.queryByLabelText('Login token')).toBeNull();
    expect(screen.getByText('Accept the note above to continue.')).toBeInTheDocument();
    await user.click(screen.getByLabelText('I understand, and this is my decision.'));
    expect(screen.getByLabelText('Login token')).toHaveAttribute('type', 'password');
  });

  it('names what is lost before removing an account, with the safe choice first and focused', async () => {
    const { user, wizard } = renderSetup({ at: '/setup/runtime', done: ['folders', 'preflight', 'dependencies', 'instance'] });
    await h1('AI provider');
    await user.click(screen.getByRole('button', { name: /^API key/ }));
    await user.type(screen.getByLabelText('API key'), CANARY);
    await user.click(screen.getByRole('button', { name: 'Test and save' }));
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
