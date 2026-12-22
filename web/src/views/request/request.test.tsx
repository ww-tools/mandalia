// A request's page and the Needs you page, against the mock kernel.
// enforces: U4 (empty and error states have a button), U5 (questions are buttons, the recommended one is marked, what
// happens if nobody answers), U6 (cancel names what is lost and asks once; Undo is a button, not a warning),
// U3 (plain words), A21/A26 (state is a sign plus words; every control reachable by keyboard)
import { act, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderApp } from '../../test/render.tsx';
import { routes } from './index.tsx';
import { handlerGroups } from '../../api/mock/handlers/registry.ts';
import { fail, route } from '../../api/mock/handlers/types.ts';
import { failing, held } from '../../test/failing.ts';

const main = (): HTMLElement => screen.getByRole('main');
const open = (at: string, scenario: Parameters<typeof renderApp>[0] = {}): ReturnType<typeof renderApp> => renderApp({ ...scenario, at, routes });

describe('a request that is being written', () => {
  it('shows four stages in a row and says what is happening now', async () => {
    open('/requests/SITE-27');
    expect(await screen.findByRole('heading', { level: 1, name: 'Contact form with a spam check' })).toBeInTheDocument();
    const stages = within(screen.getByRole('list', { name: 'Stages of this request' })).getAllByRole('listitem');
    expect(stages.map((s) => within(s).getByText(/^(Writing|Checking|Reviewing|Published)$/).textContent)).toEqual(['Writing', 'Checking', 'Reviewing', 'Published']);
    expect(stages[0]).toHaveAttribute('aria-current', 'step');
    expect(within(stages[0] as HTMLElement).getByText('Now')).toBeInTheDocument();
    expect(within(stages[1] as HTMLElement).getByText('Next')).toBeInTheDocument();
    expect(screen.getByRole('status', { name: 'What is happening' })).toHaveTextContent('The Builder is writing the change.');
  });

  it('shows the second stage as the current one while it is being checked, with the first done', async () => {
    open('/requests/SHOP-16');
    const list = await screen.findByRole('list', { name: 'Stages of this request' });
    const items = within(list).getAllByRole('listitem');
    expect(within(items[0] as HTMLElement).getByText('Done')).toBeInTheDocument();
    expect(items[1]).toHaveAttribute('aria-current', 'step');
  });

  it('shows an ordinary failure without alarm', async () => {
    const h = open('/requests/SHOP-16', { stream: true });
    await screen.findByRole('heading', { level: 1 });
    const t = h.kernel.state.tickets.find((x) => x.id === 'SHOP-16');
    if (t === undefined) throw new Error('seed changed');
    t.stage_sentence = 'Checks failed. Trying again.';
    h.kernel.audit('ticket.attempt_failed', 'SHOP-16', 'A check failed.');
    expect(await screen.findByText('Checks failed. Trying again.')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('says nothing has started for a request that was only asked for', async () => {
    open('/requests/SITE-31');
    const list = await screen.findByRole('list', { name: 'Stages of this request' });
    expect(within(list).getAllByText('Next')).toHaveLength(4);
    expect(screen.getByRole('status', { name: 'What is happening' })).toHaveTextContent('Waiting for a worker to pick it up.');
  });
});

describe('a request that is published', () => {
  it('leads with the plain result, then Try it, then Undo this change', async () => {
    open('/requests/SITE-22');
    const result = await screen.findByRole('region', { name: 'What was done' });
    expect(within(result).getByText(/Favicon is done and published/)).toBeInTheDocument();
    const buttons = within(result).getAllByRole('link').concat(within(result).getAllByRole('button'));
    const tryIt = within(result).getByRole('link', { name: 'Try it' });
    const undo = within(result).getByRole('button', { name: 'Undo this change' });
    expect(buttons).toContain(tryIt);
    expect(tryIt).toHaveAttribute('href', 'http://localhost:3000/');
    expect(tryIt.compareDocumentPosition(undo) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    // the result comes before the stages
    const stages = screen.getByRole('list', { name: 'Stages of this request' });
    expect(result.compareDocumentPosition(stages) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(within(stages).getAllByText('Done')).toHaveLength(4);
  });

  it('offers no Try it where the project has no running service', async () => {
    open('/requests/SHOP-12');
    await screen.findByRole('region', { name: 'What was done' });
    expect(screen.queryByRole('link', { name: 'Try it' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Undo this change' })).toBeInTheDocument();
  });

  it('files an undo with one click and no warning, then shows the new request', async () => {
    const { user, kernel } = open('/requests/SITE-22');
    await user.click(await screen.findByRole('button', { name: 'Undo this change' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(await screen.findByRole('heading', { level: 1, name: 'Undo: Favicon' })).toBeInTheDocument();
    expect(kernel.calls.some((c) => c.method === 'POST' && c.path === '/tickets/SITE-22/undo')).toBe(true);
  });

  it('says an undo was already asked for and links to it', async () => {
    const h = open('/requests/SITE-21', { stream: true });
    await screen.findByRole('region', { name: 'What was done' });
    const t = h.kernel.state.tickets.find((x) => x.id === 'SITE-21');
    if (t === undefined) throw new Error('seed changed');
    t.undo = { available: false, filed: 'SITE-99' };
    h.kernel.audit('ticket.changed', 'SITE-21', 'changed');
    expect(await screen.findByRole('link', { name: 'See the undo request' })).toHaveAttribute('href', '#/requests/SITE-99');
    expect(screen.queryByRole('button', { name: 'Undo this change' })).toBeNull();
  });

  it('shows what went wrong if the undo fails, with a way to try again', async () => {
    const { user, kernel } = open('/requests/SITE-22');
    const button = await screen.findByRole('button', { name: 'Undo this change' });
    kernel.failNext('POST', /\/undo$/, 'server_error', 500);
    await user.click(button);
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button', { name: /try again/i })).toBeInTheDocument();
  });
});

describe('details and the change (the two levels of detail)', () => {
  it('keeps both closed until asked, then shows how each check is made, then the change', async () => {
    const { user } = open('/requests/SITE-22');
    await screen.findByRole('region', { name: 'What was done' });
    const done = screen.getByRole('region', { name: 'Done when' });
    expect(within(done).getAllByText('Passed')).toHaveLength(2);
    expect(screen.queryByText(/How it is checked/)).toBeNull();
    const details = screen.getByRole('button', { name: 'Details' });
    expect(details).toHaveAttribute('aria-expanded', 'false');
    await user.click(details);
    expect(screen.getByText(/How it is checked: npm test/)).toBeInTheDocument();
    expect(screen.queryByText(/src\//)).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Show the change' }));
    expect(screen.getByRole('button', { name: 'Hide the change' })).toHaveAttribute('aria-expanded', 'true');
  });

  it('opens the change from the link an approval gives, with the lines of a file as text', async () => {
    open('/requests/SITE-26?change=1');
    expect(await screen.findByText(/src\/styles\/header\.css: 12 added, 4 removed/)).toBeInTheDocument();
    expect(await screen.findByLabelText('Lines changed in src/styles/header.css')).toBeInTheDocument();
    expect(screen.getByText('Three files changed.')).toBeInTheDocument();
  });

  it('says there is no change to show when there is none', async () => {
    const { user } = open('/requests/SITE-27');
    await user.click(await screen.findByRole('button', { name: 'Details' }));
    await user.click(screen.getByRole('button', { name: 'Show the change' }));
    expect(await screen.findByText('There is no change to show yet.')).toBeInTheDocument();
  });

  it('can be used from the keyboard alone', async () => {
    const { user } = open('/requests/SITE-27');
    const details = await screen.findByRole('button', { name: 'Details' });
    details.focus();
    await user.keyboard('{Enter}');
    expect(details).toHaveAttribute('aria-expanded', 'true');
    await user.keyboard('{Tab}{Enter}');
    expect(screen.getByRole('button', { name: 'Hide the change' })).toBeInTheDocument();
  });
});

describe('cancelling', () => {
  it('names what is lost, keeps the safe choice first and does nothing on Escape', async () => {
    const { user, kernel } = open('/requests/SITE-27');
    await user.click(await screen.findByRole('button', { name: 'Cancel this request' }));
    const dialog = screen.getByRole('dialog', { name: 'Cancel this request?' });
    expect(within(dialog).getByText(/The work done so far on Contact form with a spam check is thrown away\. Your project is not changed\./)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Keep it going' })).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByRole('button', { name: 'Cancel this request' })).toHaveFocus();
    expect(kernel.calls.some((c) => c.path.endsWith('/cancel'))).toBe(false);
  });

  it('cancels after one yes and offers to ask again', async () => {
    const { user, kernel } = open('/requests/SITE-27');
    await user.click(await screen.findByRole('button', { name: 'Cancel this request' }));
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel the request' }));
    expect(await screen.findByText('This request was cancelled. Your project was not changed.')).toBeInTheDocument();
    expect(kernel.state.tickets.find((x) => x.id === 'SITE-27')?.stage).toBe('cancelled');
    expect(screen.queryByRole('button', { name: 'Cancel this request' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Ask for it again' }));
    await waitFor(() => { expect(kernel.state.tickets.find((x) => x.id === 'SITE-27')?.stage).toBe('writing'); });
  });

  it('shows what happened when cancelling fails', async () => {
    const { user, kernel } = open('/requests/SITE-27');
    await user.click(await screen.findByRole('button', { name: 'Cancel this request' }));
    kernel.failNext('POST', /\/cancel$/, 'server_error', 500);
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel the request' }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('heading')).toBeInTheDocument();
    expect(within(alert).getByRole('button')).toBeInTheDocument();
  });
});

describe('what waits for the person, on the request page', () => {
  it('shows a stuck request as Stuck, in words and a sign, with the three buttons', async () => {
    const { user, kernel } = open('/requests/DOCS-9');
    const needs = await screen.findByRole('region', { name: 'Needs you' });
    expect(within(needs).getByRole('heading', { name: 'Stuck' })).toBeInTheDocument();
    expect(within(main()).getAllByText('Stuck').length).toBeGreaterThan(1);
    expect(within(needs).getByText(/The index build failed three times\./)).toBeInTheDocument();
    for (const name of ['Try again', 'Change the request', 'Cancel it']) expect(within(needs).getByRole('button', { name })).toBeInTheDocument();
    await user.click(within(needs).getByRole('button', { name: 'Try again' }));
    await waitFor(() => { expect(kernel.state.tickets.find((x) => x.id === 'DOCS-9')?.stage).toBe('writing'); });
    await waitFor(() => { expect(screen.queryByRole('region', { name: 'Needs you' })).toBeNull(); });
  });

  it('shows an approval and publishes it when approved', async () => {
    const { user, kernel } = open('/requests/SITE-26');
    const needs = await screen.findByRole('region', { name: 'Needs you' });
    await user.click(within(needs).getByRole('button', { name: 'Approve' }));
    await waitFor(() => { expect(kernel.state.tickets.find((x) => x.id === 'SITE-26')?.stage).toBe('published'); });
    expect(await screen.findByRole('region', { name: 'What was done' })).toBeInTheDocument();
  });
});

describe('errors on the request page', () => {
  it('says the request could not be found and offers Home', async () => {
    open('/requests/NOPE-1');
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('heading', { name: 'That could not be found.' })).toBeInTheDocument();
    expect(within(alert).getByRole('button', { name: 'Go to Home' })).toBeInTheDocument();
  });

  it('says what happened when the kernel fails, with Try again', async () => {
    const { kernel, user } = open('/requests/SITE-27', { scenario: 'error:server_error' });
    const alerts = await screen.findAllByRole('alert');
    const mine = alerts.find((a) => within(a).queryByRole('button', { name: /try again/i }) !== null);
    expect(mine).toBeDefined();
    kernel.setScenario('default');
    await user.click(within(mine as HTMLElement).getByRole('button', { name: /try again/i }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Contact form with a spam check' })).toBeInTheDocument();
  });
});

describe('the Needs you page', () => {
  it('lists everything that waits, oldest first, in one list', async () => {
    open('/needs-you');
    const list = await screen.findByRole('list', { name: 'Things waiting for you' });
    const leads = within(list).getAllByRole('heading', { level: 3 }).map((h) => h.textContent);
    expect(leads).toEqual(['Something only you can do', 'A question', 'Stuck', 'Waiting for your yes']);
  });

  it('answers a question with buttons, marks the recommended one and says what happens if nobody answers', async () => {
    const { user, kernel } = open('/needs-you');
    const group = await screen.findByRole('group', { name: 'Which currency should prices be shown in?' });
    const buttons = within(group).getAllByRole('button').map((b) => b.textContent);
    expect(buttons).toEqual(['US dollars', 'Both, side by side', 'Euros']);
    expect(within(group).getAllByText('Recommended')).toHaveLength(1);
    expect(within(group).getByText('Prices stay in dollars. Euros can be added later.')).toBeInTheDocument();
    expect(within(group).getByText(/^If you do nothing, US dollars are used on .*24/)).toBeInTheDocument();
    expect(within(group).getByRole('button', { name: 'US dollars' })).toHaveClass('ui-btn--main');
    await user.click(within(group).getByRole('button', { name: 'Both, side by side' }));
    await waitFor(() => { expect(screen.queryByRole('group', { name: 'Which currency should prices be shown in?' })).toBeNull(); });
    expect(kernel.state.needsYou.some((n) => n.id === 'Q-1')).toBe(false);
    expect(screen.getByRole('heading', { level: 1, name: 'Needs you' })).toHaveFocus();
  });

  it('answers a question using only the keyboard', async () => {
    const { user, kernel } = open('/needs-you');
    const group = await screen.findByRole('group', { name: 'Which currency should prices be shown in?' });
    within(group).getByRole('button', { name: 'US dollars' }).focus();
    await user.keyboard('{Tab}{Tab}{Enter}');
    await waitFor(() => { expect(kernel.state.needsYou.some((n) => n.id === 'Q-1')).toBe(false); });
  });

  it('shows a thing only a person can do with its buttons', async () => {
    const { user, kernel } = open('/needs-you');
    const group = await screen.findByRole('group', { name: 'Add the shop logo to the project. Only you have the file.' });
    expect(within(group).getByRole('button', { name: 'I did it' })).toHaveClass('ui-btn--main');
    await user.click(within(group).getByRole('button', { name: 'Skip it for now' }));
    await waitFor(() => { expect(kernel.state.needsYou.some((n) => n.id === 'TD-1')).toBe(false); });
  });

  it('approves, or asks for changes with a note, or shows the change', async () => {
    const { user, kernel } = open('/needs-you');
    const group = await screen.findByRole('group', { name: 'New header colours' });
    expect(within(group).getAllByRole('button').map((b) => b.textContent)).toEqual(['Approve', 'Show the change', 'Ask for changes']);
    await user.click(within(group).getByRole('button', { name: 'Ask for changes' }));
    await user.type(screen.getByRole('textbox', { name: 'What should be changed?' }), 'Use softer colours');
    await user.click(screen.getByRole('button', { name: 'Send it back' }));
    await waitFor(() => { expect(kernel.state.needsYou.some((n) => n.id === 'NY-1')).toBe(false); });
    expect(kernel.state.tickets.find((x) => x.id === 'SITE-26')?.stage).toBe('writing');
  });

  it('opens the change of an approval on its request page', async () => {
    const { user } = open('/needs-you');
    const group = await screen.findByRole('group', { name: 'New header colours' });
    await user.click(within(group).getByRole('button', { name: 'Show the change' }));
    expect(await screen.findByText(/src\/theme\.ts: 6 added, 2 removed/)).toBeInTheDocument();
  });

  it('shows what was tried for a stuck request and the three buttons', async () => {
    const { user, kernel } = open('/needs-you');
    const group = await screen.findByRole('group', { name: 'Search index for the docs' });
    const item = group.closest('li');
    if (item === null) throw new Error('no entry');
    expect(within(item).getByText('What was tried')).toBeInTheDocument();
    expect(within(item).getByText(/The index build failed three times\. Each try stopped at the same step\./)).toBeInTheDocument();
    expect(within(group).getAllByRole('button').map((b) => b.textContent)).toEqual(['Try again', 'Change the request', 'Cancel it']);
    await user.click(within(group).getByRole('button', { name: 'Change the request' }));
    await user.type(screen.getByRole('textbox', { name: 'What should change in the request?' }), 'Skip the search index for now');
    await user.click(screen.getByRole('button', { name: 'Try again with this change' }));
    await waitFor(() => { expect(kernel.state.needsYou.some((n) => n.id === 'ST-1')).toBe(false); });
    expect(kernel.state.tickets.find((x) => x.id === 'DOCS-9')?.body).toContain('Skip the search index for now');
  });

  it('asks once before cancelling a stuck request, and names what is lost', async () => {
    const { user, kernel } = open('/needs-you');
    const group = await screen.findByRole('group', { name: 'Search index for the docs' });
    await user.click(within(group).getByRole('button', { name: 'Cancel it' }));
    const dialog = screen.getByRole('dialog', { name: 'Cancel this request?' });
    expect(within(dialog).getByText(/is thrown away/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: 'Cancel the request' }));
    await waitFor(() => { expect(kernel.state.tickets.find((x) => x.id === 'DOCS-9')?.stage).toBe('cancelled'); });
  });

  it('says what to do first when nothing waits, with one button', async () => {
    open('/needs-you', { scenario: 'empty' });
    expect(await screen.findByText(/Nothing is waiting for you\./)).toBeInTheDocument();
    const buttons = within(main()).getAllByRole('button');
    expect(buttons.map((b) => b.textContent)).toEqual(['Write a request']);
  });

  it('says what happened when it cannot read the list, with Try again', async () => {
    open('/needs-you', { scenario: 'error:server_error' });
    const alerts = await screen.findAllByRole('alert');
    const mine = alerts.find((a) => main().contains(a));
    expect(mine).toBeDefined();
    expect(within(mine as HTMLElement).getByRole('button', { name: /try again/i })).toBeInTheDocument();
  });

  it('shows what happened when an answer is refused, without losing the question', async () => {
    const { user, kernel } = open('/needs-you');
    const group = await screen.findByRole('group', { name: 'Which currency should prices be shown in?' });
    kernel.failNext('POST', /\/questions\//, 'conflict', 409);
    await user.click(within(group).getByRole('button', { name: 'Euros' }));
    const alert = await screen.findByRole('alert');
    expect(within(alert).getByRole('button')).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Which currency should prices be shown in?' })).toBeInTheDocument();
  });
});

describe('review fixes', () => {
  it('gives every button description its own element id, even when two entries share an option name', async () => {
    const { kernel } = open('/needs-you', { stream: true });
    await screen.findByRole('list', { name: 'Things waiting for you' });
    const first = kernel.state.needsYou.find((n) => n.kind === 'question');
    if (first === undefined || first.kind !== 'question') throw new Error('seed changed');
    kernel.state.needsYou.push({ ...first, id: 'Q-2', asked_at: new Date().toISOString() });
    kernel.audit('question.asked', 'Q-2', 'asked');
    await waitFor(() => { expect(screen.getAllByRole('group', { name: first.text })).toHaveLength(2); });
    const container = main();
    const ids = [...container.querySelectorAll('[id]')].map((e) => e.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('never offers Try it for an address that is not a web address', async () => {
    const h = open('/requests/SITE-22', { stream: true });
    await screen.findByRole('link', { name: 'Try it' });
    const t = h.kernel.state.tickets.find((x) => x.id === 'SITE-22');
    if (t === undefined) throw new Error('seed changed');
    t.try_it = { url: 'javascript:alert(1)' };
    h.kernel.audit('ticket.changed', 'SITE-22', 'changed');
    await waitFor(() => { expect(screen.queryByRole('link', { name: 'Try it' })).toBeNull(); });
  });

  it('writes the age of an entry without "ago" after "just now"', async () => {
    open('/needs-you');
    await screen.findByRole('list', { name: 'Things waiting for you' });
    expect(main().textContent ?? '').not.toMatch(/ago/);
  });
});

// Added by the review of this piece.
describe('the lines of a change, at the edges', () => {
  const at = (answer: Parameters<typeof route<'GET /tickets/{id}/diff'>>[1]): ReturnType<typeof renderApp> =>
    renderApp({ at: '/requests/SITE-26?change=1', routes, groups: [[route('GET /tickets/{id}/diff', answer)], ...handlerGroups] });

  it('says so when the lines cannot be read, and still lists the files', async () => {
    at(() => fail(500, 'server_error', 'broke'));
    expect(await screen.findByText('The changed lines could not be read.')).toBeInTheDocument();
    expect(screen.getByText(/src\/styles\/header\.css:/)).toBeInTheDocument();
  });

  it('puts only the start of a very long file on the page, and says so', async () => {
    at(() => ({ ticket: 'SITE-26', commit: null, left_out: 0, files: [{ path: 'src/styles/header.css', added: 1, removed: 0, cut: false, patch: `+${'x'.repeat(200_000)}` }] }));
    const patch = await screen.findByLabelText('Lines changed in src/styles/header.css');
    expect(patch.textContent).toHaveLength(100_000);
    expect(screen.getByText('Only the start of the file is shown.')).toBeInTheDocument();
  });
});

describe('text an agent wrote', () => {
  it('is shown as written and never drawn', async () => {
    const patch = '+<img src=x onerror=alert(1)><b>bold</b>';
    renderApp({ at: '/requests/SITE-26?change=1', routes, groups: [[route('GET /tickets/{id}/diff', () => ({ ticket: 'SITE-26', commit: null, left_out: 0, files: [{ path: 'src/styles/header.css', added: 1, removed: 0, cut: false, patch }] }))], ...handlerGroups] });
    const shown = await screen.findByLabelText('Lines changed in src/styles/header.css');
    expect(shown.textContent).toBe(patch);
    expect(shown.children).toHaveLength(0);
  });
});

describe('"Try again" after a failed action', () => {
  const retry = (): HTMLElement => within(screen.getByRole('alert')).getByRole('button', { name: 'Try again' });
  const QUESTION = 'Which currency should prices be shown in?';

  it('U4 sends the same answer again, and a double press sends once', async () => {
    const { user, client, kernel } = open('/needs-you');
    const group = await screen.findByRole('group', { name: QUESTION });
    const { sent } = failing(client, 'POST /questions/{id}/answer');
    await user.click(within(group).getByRole('button', { name: 'Euros' }));
    await screen.findByRole('alert');
    await user.dblClick(retry());
    await waitFor(() => { expect(kernel.state.needsYou.some((n) => n.id === 'Q-1')).toBe(false); });
    expect(sent).toHaveLength(2);
    expect(sent[1]).toEqual(sent[0]);
  });

  it('U4 sends the same note again and keeps it typed', async () => {
    const { user, client, kernel } = open('/requests/SITE-26');
    const needs = await screen.findByRole('region', { name: 'Needs you' });
    const { sent } = failing(client, 'POST /approvals/{step}/decide', 2);
    await user.click(within(needs).getByRole('button', { name: 'Ask for changes' }));
    await user.type(screen.getByLabelText('What should be changed?'), 'Darker, please');
    await user.click(screen.getByRole('button', { name: 'Send it back' }));
    await screen.findByRole('alert');
    await user.click(retry());
    await screen.findByRole('alert');
    expect(screen.getByLabelText('What should be changed?')).toHaveValue('Darker, please');
    await user.click(retry());
    await waitFor(() => { expect(kernel.state.needsYou.some((n) => n.id === 'NY-1')).toBe(false); });
    expect(sent).toHaveLength(3);
    expect(sent[2]).toEqual(sent[0]);
    expect(sent[0]).toMatchObject({ body: { approved: false, note: 'Darker, please' } });
  });

  it('U6 never repeats an approval the person moved away from', async () => {
    const { user, client } = open('/requests/SITE-26');
    const needs = await screen.findByRole('region', { name: 'Needs you' });
    failing(client, 'POST /approvals/{step}/decide');
    await user.click(within(needs).getByRole('button', { name: 'Approve' }));
    await screen.findByRole('alert');
    await user.click(within(needs).getByRole('button', { name: 'Ask for changes' }));
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('U4 restarts a stuck request with the same change, and cancels again after a failed cancel', async () => {
    const { user, client, kernel } = open('/needs-you');
    await screen.findByRole('group', { name: QUESTION });
    const changed = failing(client, 'POST /tickets/{id}/restart');
    await user.click(screen.getByRole('button', { name: 'Change the request' }));
    await user.type(screen.getByLabelText('What should change in the request?'), 'Use the small index');
    await user.click(screen.getByRole('button', { name: 'Try again with this change' }));
    await screen.findByRole('alert');
    expect(screen.getByLabelText('What should change in the request?')).toHaveValue('Use the small index');
    await user.click(retry());
    await waitFor(() => { expect(kernel.state.needsYou.some((n) => n.id === 'ST-1')).toBe(false); });
    expect(changed.sent).toHaveLength(2);
    expect(changed.sent[1]).toEqual(changed.sent[0]);
  });

  it('U4 cancels the request again after a failed cancel', async () => {
    const { user, client, kernel } = open('/requests/SITE-27');
    await screen.findByRole('heading', { level: 1 });
    const { sent } = failing(client, 'POST /tickets/{id}/cancel');
    await user.click(screen.getByRole('button', { name: 'Cancel this request' }));
    await user.click(screen.getByRole('button', { name: 'Cancel the request' }));
    await screen.findByRole('alert');
    await user.click(retry());
    await waitFor(() => { expect(kernel.state.tickets.find((x) => x.id === 'SITE-27')?.stage).toBe('cancelled'); });
    expect(sent).toHaveLength(2);
  });

  it('U4 reads the list again when the kernel says it was already answered', async () => {
    const { user, client, kernel } = open('/needs-you');
    const group = await screen.findByRole('group', { name: QUESTION });
    const { sent } = failing(client, 'POST /questions/{id}/answer', 1, 'conflict', 409);
    // Answered in another window.
    kernel.state.needsYou = kernel.state.needsYou.filter((n) => n.id !== 'Q-1');
    await user.click(within(group).getByRole('button', { name: 'Euros' }));
    await waitFor(() => { expect(screen.queryByRole('group', { name: QUESTION })).toBeNull(); });
    expect(sent).toHaveLength(1);
  });
});

describe('choosing something else around a send', () => {
  it('U6 does not open the note while an approval is on its way, so "Try again" cannot approve behind it', async () => {
    const { user, client } = open('/requests/SITE-26');
    const needs = await screen.findByRole('region', { name: 'Needs you' });
    const approval = held(client, 'POST /approvals/{step}/decide');
    await user.click(within(needs).getByRole('button', { name: 'Approve' }));
    await user.click(within(needs).getByRole('button', { name: 'Ask for changes' }));
    expect(screen.queryByLabelText('What should be changed?')).toBeNull();
    act(() => { approval.fail(); });
    await screen.findByRole('alert');
  });

  it('U6 drops a failed cancel once the person answers what the request was waiting for', async () => {
    const { user, client } = open('/requests/SITE-26');
    const needs = await screen.findByRole('region', { name: 'Needs you' });
    failing(client, 'POST /tickets/{id}/cancel');
    await user.click(screen.getByRole('button', { name: 'Cancel this request' }));
    await user.click(screen.getByRole('button', { name: 'Cancel the request' }));
    await screen.findByRole('alert');
    await user.click(within(needs).getByRole('button', { name: 'Approve' }));
    await waitFor(() => { expect(screen.queryByRole('alert')).toBeNull(); });
  });
});
