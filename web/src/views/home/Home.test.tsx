// The home view: Your requests, Needs you and Activity, in every state.
// enforces: U4 (each empty and error state has its words and button), U5 (a question is buttons, the recommended one marked),
// U6 (cancelling a request names what is lost and asks once), U2, U3 (plain words), A26 (state is a sign plus words), spec 14 section 4
import { act, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { empty, fail, renderHome, renderHomeWith, route } from './testkit.tsx';
import { failing, held } from '../../test/failing.ts';

async function ready(): Promise<void> {
  await screen.findByRole('heading', { name: 'Your requests' });
  await screen.findByRole('region', { name: 'Needs you' });
}

describe('the board', () => {
  it('draws the five columns with their counts and the Building limit', async () => {
    renderHome();
    await ready();
    const board = screen.getByRole('region', { name: 'Your requests' });
    const heads = within(board)
      .getAllByRole('heading', { level: 3 })
      .map((h) => h.textContent);
    expect(heads).toEqual(['Asked6', 'Building4 of 4 workers', 'Checking2', 'Ready for you1', 'Done today5']);
  });

  it('says it all in one sentence', async () => {
    renderHome();
    await ready();
    expect(screen.getByText('Four are being built, two are being checked and six are waiting. Five were finished today.')).toBeInTheDocument();
  });

  it('writes two lines for an entry: the request, then project, who has it and for how long', async () => {
    renderHome();
    await ready();
    const col = screen.getByRole('list', { name: 'Building' });
    const entry = within(col).getByRole('button', { name: /Refund endpoint/ });
    expect(entry).toHaveTextContent('Refund endpoint');
    expect(entry).toHaveTextContent('shop-api, Builder, 31 min');
  });

  // enforces: A26
  it('marks a stuck request with the word Stuck and a request that needs you with the words Needs you', async () => {
    renderHome();
    await ready();
    const building = screen.getByRole('list', { name: 'Building' });
    const stuck = within(building).getByRole('button', { name: /Search index for the docs/ });
    expect(stuck).toHaveTextContent('Stuck');
    expect(stuck.querySelector('.sign--stuck')).not.toBeNull();
    const asked = screen.getByRole('list', { name: 'Asked' });
    const waiting = within(asked).getByRole('button', { name: /Prices in two currencies/ });
    expect(waiting).toHaveTextContent('Needs you');
    expect(waiting.querySelector('.sign--needs')).not.toBeNull();
  });

  it('puts the quieter Done today entries on one line with the time', async () => {
    renderHome();
    await ready();
    const done = screen.getByRole('list', { name: 'Done today' });
    expect(within(done).getAllByRole('button')).toHaveLength(5);
    expect(within(done).getByRole('button', { name: /Faster tests/ })).toHaveTextContent('2:55 PM');
  });

  it('selecting an entry shows only its activity and offers Show the change', async () => {
    const h = renderHome();
    await ready();
    const col = screen.getByRole('list', { name: 'Building' });
    await h.user.click(within(col).getByRole('button', { name: /Refund endpoint/ }));
    expect(within(col).getByRole('button', { name: 'Show the change' })).toBeInTheDocument();
    const activity = screen.getByRole('complementary', { name: 'Activity' });
    await within(activity).findByText(/started Refund endpoint on shop-api/);
    expect(within(activity).queryByText(/ran the tests in my-site/)).toBeNull();
    expect(within(activity).getByText('Showing only Refund endpoint.')).toBeInTheDocument();
    await h.user.click(within(col).getByRole('button', { name: 'Show the change' }));
    expect(await screen.findByTestId('elsewhere')).toHaveTextContent('/requests/SHOP-17');
  });

  it('can be selected and released from the keyboard', async () => {
    const h = renderHome();
    await ready();
    const col = screen.getByRole('list', { name: 'Checking' });
    const entry = within(col).getByRole('button', { name: /Faster product list/ });
    entry.focus();
    await h.user.keyboard('{Enter}');
    expect(entry).toHaveAttribute('aria-pressed', 'true');
    await h.user.keyboard(' ');
    expect(entry).toHaveAttribute('aria-pressed', 'false');
  });

  it('keeps a heavy board whole: nothing is cut when there is room', async () => {
    renderHome({ scenario: 'busy' });
    await ready();
    const asked = await screen.findByRole('list', { name: 'Asked' });
    await waitFor(() => {
      expect(within(asked).getAllByRole('button').length).toBeGreaterThan(10);
    });
  });
});

describe('a column that does not fit', () => {
  const original = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'clientHeight');
  const originalOffset = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'offsetHeight');
  afterEach(() => {
    if (original !== undefined) Object.defineProperty(HTMLElement.prototype, 'clientHeight', original);
    else Reflect.deleteProperty(HTMLElement.prototype, 'clientHeight');
    if (originalOffset !== undefined) Object.defineProperty(HTMLElement.prototype, 'offsetHeight', originalOffset);
    else Reflect.deleteProperty(HTMLElement.prototype, 'offsetHeight');
  });

  // enforces: spec 14 section 4 rule 2
  it('shows as many entries as fit and then "n more", and the button opens the rest', async () => {
    Object.defineProperty(HTMLElement.prototype, 'clientHeight', { configurable: true, get: () => 200 });
    Object.defineProperty(HTMLElement.prototype, 'offsetHeight', { configurable: true, get: () => 60 });
    const h = renderHome();
    await ready();
    const asked = screen.getByRole('list', { name: 'Asked' });
    expect(within(asked).getAllByRole('listitem')).toHaveLength(2);
    await h.user.click(screen.getByRole('button', { name: '4 more' }));
    expect(within(asked).getAllByRole('listitem')).toHaveLength(6);
    await h.user.click(screen.getByRole('button', { name: 'Show fewer' }));
    expect(within(asked).getAllByRole('listitem')).toHaveLength(2);
  });
});

describe('Needs you', () => {
  // enforces: spec 14 section 4 rule 1
  it('is above the board, with the first item in full and the rest as one line each saying what kind', async () => {
    renderHome();
    await ready();
    const need = screen.getByRole('region', { name: 'Needs you' });
    expect(within(need).getByRole('heading', { level: 2 })).toHaveTextContent('Four things are waiting for you');
    // oldest first (spec 11-app 4.5): the step only the person can do has waited longest
    expect(within(need).getByRole('heading', { level: 3 })).toHaveTextContent('On shop-api');
    expect(within(need).getByText('Add the shop logo to the project. Only you have the file.')).toBeInTheDocument();
    expect(within(need).getByRole('button', { name: 'I did it' })).toBeInTheDocument();
    const others = within(need).getByRole('list', { name: 'Also waiting' });
    const lines = within(others).getAllByRole('listitem');
    expect(lines).toHaveLength(3);
    expect(lines[0]).toHaveTextContent('A question on shop-api');
    expect(lines[1]).toHaveTextContent('Stuck on docs');
    expect(lines[2]).toHaveTextContent('Waiting for your yes on my-site');
    const board = screen.getByRole('region', { name: 'Your requests' });
    expect(need.compareDocumentPosition(board) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it('a line can be opened in full, and shows the approval with its three buttons', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(screen.getByRole('button', { name: /^Look at it/ }));
    const need = screen.getByRole('region', { name: 'Needs you' });
    expect(within(need).getByRole('heading', { level: 3 })).toHaveTextContent('New header colours on my-site');
    expect(within(need).getByRole('heading', { level: 3 })).toHaveFocus();
    expect(within(need).getByRole('button', { name: 'Approve' })).toBeInTheDocument();
    expect(within(need).getByRole('button', { name: 'Show the change' })).toBeInTheDocument();
    expect(within(need).getByRole('button', { name: 'Ask for changes' })).toBeInTheDocument();
  });

  it('approving publishes it, and the board and the list update', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(screen.getByRole('button', { name: /^Look at it/ }));
    await h.user.click(screen.getByRole('button', { name: 'Approve' }));
    await waitFor(() => {
      expect(within(screen.getByRole('region', { name: 'Needs you' })).getByRole('heading', { level: 2 })).toHaveTextContent('Three things are waiting for you');
    });
    const done = await screen.findByRole('list', { name: 'Done today' });
    await waitFor(() => {
      expect(within(done).getByRole('button', { name: /New header colours/ })).toBeInTheDocument();
    });
  });

  // enforces: U5
  it('answers a question with buttons, the recommended one marked, and says what happens if nobody answers', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(screen.getByRole('button', { name: /^Answer/ }));
    const group = await screen.findByRole('group', { name: 'Which currency should prices be shown in?' });
    const buttons = within(group).getAllByRole('button');
    expect(buttons.map((b) => b.textContent)).toEqual(['US dollars', 'Both, side by side', 'Euros']);
    expect(within(group).getByText('Recommended')).toBeInTheDocument();
    expect(screen.getByText(/If you do nothing, US dollars are used on /)).toBeInTheDocument();
    await h.user.click(within(group).getByRole('button', { name: 'US dollars' }));
    await waitFor(() => {
      expect(screen.queryByRole('group', { name: 'Which currency should prices be shown in?' })).toBeNull();
    });
    expect(h.kernel.state.needsYou.find((n) => n.id === 'Q-1')).toBeUndefined();
  });

  it('shows what was tried for a stuck request, with three buttons', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(screen.getByRole('button', { name: /^Read it/ }));
    const need = screen.getByRole('region', { name: 'Needs you' });
    expect(await within(need).findByText('What was tried')).toBeInTheDocument();
    expect(within(need).getByText('The index build failed three times.')).toBeInTheDocument();
    const names = within(need)
      .getAllByRole('button')
      .map((b) => b.textContent);
    expect(names).toEqual(expect.arrayContaining(['Try again', 'Change the request', 'Cancel it']));
  });

  it('tries a stuck request again', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(screen.getByRole('button', { name: /^Read it/ }));
    await h.user.click(await screen.findByRole('button', { name: 'Try again' }));
    await waitFor(() => {
      expect(h.kernel.state.tickets.find((x) => x.id === 'DOCS-9')?.stage).toBe('writing');
    });
  });

  // enforces: U6
  it('asks once before cancelling a request, says what is lost, and puts the safe choice first', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(screen.getByRole('button', { name: /^Read it/ }));
    await h.user.click(await screen.findByRole('button', { name: 'Cancel it' }));
    const dialog = await screen.findByRole('dialog', { name: 'Cancel this request?' });
    expect(within(dialog).getByText(/will not be finished/)).toBeInTheDocument();
    const first = within(dialog).getAllByRole('button')[0];
    expect(first).toHaveTextContent('Keep the request');
    expect(first).toHaveFocus();
    await h.user.click(within(dialog).getByRole('button', { name: 'Keep the request' }));
    expect(h.kernel.state.tickets.find((x) => x.id === 'DOCS-9')?.stage).toBe('stuck');
    await h.user.click(await screen.findByRole('button', { name: 'Cancel it' }));
    await h.user.click(await screen.findByRole('button', { name: 'Cancel the request' }));
    await waitFor(() => {
      expect(h.kernel.state.tickets.find((x) => x.id === 'DOCS-9')?.stage).toBe('cancelled');
    });
  });

  it('asks for changes with a note, and sends the request back', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(screen.getByRole('button', { name: /^Look at it/ }));
    await h.user.click(screen.getByRole('button', { name: 'Ask for changes' }));
    await h.user.type(screen.getByRole('textbox', { name: 'What should change?' }), 'Use a darker pink');
    await h.user.click(screen.getByRole('button', { name: 'Send it back' }));
    await waitFor(() => {
      expect(h.kernel.state.tickets.find((x) => x.id === 'SITE-26')?.stage).toBe('writing');
    });
  });

  it('does a step that only the person can do', async () => {
    const h = renderHome();
    await ready();
    expect(screen.getByText('Add the shop logo to the project. Only you have the file.')).toBeInTheDocument();
    await h.user.click(screen.getByRole('button', { name: 'I did it' }));
    await waitFor(() => {
      expect(h.kernel.state.needsYou.some((n) => n.id === 'TD-1')).toBe(false);
    });
  });

  it('goes to the request page for Show the change', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(screen.getByRole('button', { name: /^Look at it/ }));
    const need = screen.getByRole('region', { name: 'Needs you' });
    await h.user.click(within(need).getByRole('button', { name: 'Show the change' }));
    expect(await screen.findByTestId('elsewhere')).toHaveTextContent('/requests/SITE-26');
  });

  // enforces: U4
  it('shows an action that failed with what happened, what it means and a button', async () => {
    const h = renderHomeWith([route('POST /approvals/{step}/decide', () => fail(500, 'server_error', 'no'))]);
    await ready();
    await h.user.click(screen.getByRole('button', { name: /^Look at it/ }));
    await h.user.click(screen.getByRole('button', { name: 'Approve' }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Something went wrong inside mandalia.');
    expect(alert).toHaveTextContent('Your work is safe.');
    expect(within(alert).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    expect(h.kernel.state.needsYou.some((n) => n.id === 'NY-1')).toBe(true);
  });

  it('says so quietly when nothing waits', async () => {
    renderHomeWith([route('GET /needs-you', () => empty())]);
    await ready();
    expect(screen.getByText('Nothing is waiting for you.')).toBeInTheDocument();
  });

  it('collapses a long list of waiting items behind "n more"', async () => {
    const h = renderHomeWith([
      route('GET /needs-you', (_r, k) => ({
        items: Array.from({ length: 6 }, (_v, i) => ({
          id: `X-${i}`,
          project: 'docs',
          project_name: 'docs',
          ticket: null,
          ticket_title: null,
          asked_at: k.state.now.toISOString(),
          kind: 'todo' as const,
          text: `Step ${i}`,
          buttons: [],
        })),
        next: null,
      })),
    ]);
    await ready();
    const others = screen.getByRole('list', { name: 'Also waiting' });
    expect(within(others).getAllByRole('listitem')).toHaveLength(4);
    await h.user.click(within(others).getByRole('button', { name: '2 more' }));
    expect(within(others).getAllByRole('listitem')).toHaveLength(5);
  });
});

describe('Activity', () => {
  it('is ruled like a notebook: the time in the margin, newest first, the actor in front', async () => {
    renderHome();
    await ready();
    const activity = await screen.findByRole('complementary', { name: 'Activity' });
    const list = await within(activity).findByRole('list', { name: 'Activity' });
    const first = within(list).getAllByRole('listitem')[0];
    expect(first).toHaveTextContent('3:02 PM');
    expect(first).toHaveTextContent('Reviewer finished checking New header colours on my-site. Nothing blocks it.');
    expect(within(activity).getByText('Who may do what')).toBeInTheDocument();
    expect(within(activity).getByText(/Nothing is published until you approve it/)).toBeInTheDocument();
  });

  it('opens a line to its exact command, and closes it again', async () => {
    const h = renderHome();
    await ready();
    const activity = await screen.findByRole('complementary', { name: 'Activity' });
    const line = await within(activity).findByRole('button', { name: /ran the tests in my-site/ });
    expect(within(activity).queryByText('npm test')).toBeNull();
    await h.user.click(line);
    expect(within(activity).getByText('npm test')).toBeInTheDocument();
    expect(within(activity).getByText('212 passed, 0 failed, 41 s')).toBeInTheDocument();
    await h.user.click(line);
    expect(within(activity).queryByText('npm test')).toBeNull();
  });

  it('opens a changed-files line, and says plainly when nothing is behind a line', async () => {
    const h = renderHome();
    await ready();
    const activity = await screen.findByRole('complementary', { name: 'Activity' });
    await h.user.click(await within(activity).findByRole('button', { name: /finished checking New header colours/ }));
    expect(within(activity).getByText('Three files changed.')).toBeInTheDocument();
    expect(within(activity).getByText('src/styles/header.css: 12 added, 4 removed')).toBeInTheDocument();
    await h.user.click(within(activity).getByRole('button', { name: /has a question about Prices/ }));
    expect(within(activity).getByText('No command, file or change is behind this line.')).toBeInTheDocument();
  });

  it('has two tabs: Everything and One request, which says how to pick one', async () => {
    const h = renderHome();
    await ready();
    const activity = await screen.findByRole('complementary', { name: 'Activity' });
    await h.user.click(within(activity).getByRole('button', { name: 'One request' }));
    expect(within(activity).getByText('Pick a request on the board to see only its activity.')).toBeInTheDocument();
    await h.user.click(within(activity).getByRole('button', { name: 'Everything' }));
    expect(await within(activity).findByText(/ran the tests in my-site/)).toBeInTheDocument();
  });

  it('can be hidden, and the top bar brings it back', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(await screen.findByRole('button', { name: 'Hide activity' }));
    expect(screen.queryByRole('complementary', { name: 'Activity' })).toBeNull();
    await h.user.click(screen.getByRole('button', { name: 'Show activity' }));
    expect(await screen.findByRole('complementary', { name: 'Activity' })).toBeInTheDocument();
  });

  // enforces: spec 14 section 4 rule 5
  it('only reads: opening a line adds no button that changes anything', async () => {
    const h = renderHome();
    await ready();
    const activity = await screen.findByRole('complementary', { name: 'Activity' });
    await h.user.click(await within(activity).findByRole('button', { name: /ran the tests in my-site/ }));
    // every button is a line that opens, a tab, Hide, or "Show earlier activity": none acts on a request
    const acting = within(activity)
      .getAllByRole('button')
      .filter((b) => !b.hasAttribute('aria-pressed') && !b.hasAttribute('aria-expanded') && !['Hide activity', 'Show earlier activity'].includes(b.getAttribute('aria-label') ?? b.textContent ?? ''));
    expect(acting).toEqual([]);
  });

  it('shows earlier lines on request', async () => {
    const h = renderHome({ scenario: 'busy' });
    await ready();
    const activity = await screen.findByRole('complementary', { name: 'Activity' });
    const more = await within(activity).findByRole('button', { name: 'Show earlier activity' });
    const before = within(activity).getAllByRole('listitem').length;
    await h.user.click(more);
    await waitFor(() => {
      expect(within(activity).getAllByRole('listitem').length).toBeGreaterThan(before);
    });
  });

  it('says what to expect when there is nothing yet', async () => {
    renderHomeWith([route('GET /activity', () => empty())]);
    await ready();
    expect(await screen.findByText('Nothing has happened yet. Activity appears here as work starts.')).toBeInTheDocument();
  });

  // enforces: U4
  it('shows an error with a button when it cannot be read', async () => {
    renderHomeWith([route('GET /activity', () => fail(500, 'server_error', 'no'))]);
    await ready();
    const activity = await screen.findByRole('complementary', { name: 'Activity' });
    expect(await within(activity).findByText('Something went wrong inside mandalia.')).toBeInTheDocument();
    expect(within(activity).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});

describe('the project filter', () => {
  // enforces: spec 14 section 4 rule 3
  it('applies to the board, Needs you and Activity together', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(screen.getByRole('button', { name: 'docs' }));
    const board = screen.getByRole('region', { name: 'Your requests' });
    await waitFor(() => {
      expect(within(board).queryByText('Refund endpoint')).toBeNull();
    });
    expect(within(board).getByText('Rewrite the getting-started page')).toBeInTheDocument();
    const need = screen.getByRole('region', { name: 'Needs you' });
    await waitFor(() => {
      expect(within(need).getByRole('heading', { level: 2 })).toHaveTextContent('One thing is waiting for you');
    });
    expect(within(need).getByRole('heading', { level: 3 })).toHaveTextContent('Search index for the docs on docs');
    const activity = screen.getByRole('complementary', { name: 'Activity' });
    await waitFor(() => {
      expect(within(activity).queryByText(/ran the tests in my-site/)).toBeNull();
    });
    expect(within(activity).getByText(/read the three failed builds/)).toBeInTheDocument();
  });
});

describe('the sentence', () => {
  it('leaves out what is zero and says so when nothing is being worked on', async () => {
    renderHomeWith([route('GET /tickets', (_r, k) => ({ items: k.state.tickets.filter((x) => x.column === 'done_today'), next: null }))]);
    await ready();
    expect(screen.getByText('Nothing is being worked on. Five were finished today.')).toBeInTheDocument();
  });

  it('uses "one" for one', async () => {
    renderHomeWith([route('GET /tickets', (_r, k) => ({ items: k.state.tickets.filter((x) => x.column === 'ready_for_you' || x.id === 'SHOP-16'), next: null }))]);
    await ready();
    expect(screen.getByText('One is being checked.')).toBeInTheDocument();
  });
});

describe('pause and spending', () => {
  it('says when all work is paused and resumes with one button', async () => {
    const h = renderHome({ scenario: 'paused' });
    await ready();
    const notice = await screen.findByRole('region', { name: 'All work is paused.' });
    expect(notice).toHaveTextContent('Nothing new starts until you resume.');
    await h.user.click(within(notice).getByRole('button', { name: 'Resume' }));
    await waitFor(() => {
      expect(screen.queryByRole('region', { name: 'All work is paused.' })).toBeNull();
    });
    expect(h.kernel.state.paused).toBe(false);
  });

  it('shows the allowance meter with when it resets', async () => {
    renderHome();
    await ready();
    const usage = await screen.findByRole('region', { name: 'Spending and allowance' });
    expect(within(usage).getByText('AI provider, this week')).toBeInTheDocument();
    expect(within(usage).getByRole('meter')).toHaveAttribute('aria-valuenow', '62');
  });
});

describe('empty states', () => {
  // enforces: U4, spec 11-app 4.1
  it('with no project, the only thing on the page is Add a project', async () => {
    const h = renderHome({ scenario: 'empty' });
    expect(await screen.findByText(/You have no project yet\./)).toBeInTheDocument();
    const main = screen.getByRole('main');
    expect(within(main).getAllByRole('button')).toHaveLength(1);
    expect(within(main).queryByRole('textbox')).toBeNull();
    await h.user.click(within(main).getByRole('button', { name: 'Add a project' }));
    expect(await screen.findByTestId('elsewhere')).toHaveTextContent('/projects/add');
  });

  // enforces: U4, spec 14 section 4 rule 6
  it('with nothing on the board, says so and points at the ask box with one button', async () => {
    const h = renderHomeWith([route('GET /tickets', () => empty()), route('GET /needs-you', () => empty()), route('GET /activity', () => empty())]);
    expect(await screen.findByText(/Nothing is on the board yet\./)).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: 'Asked' })).toBeNull();
    const board = screen.getByRole('region', { name: 'Your requests' });
    expect(within(board).getAllByRole('button')).toHaveLength(1);
    await h.user.click(within(board).getByRole('button', { name: 'Write the first request' }));
    expect(screen.getByRole('textbox', { name: 'What should be made next?' })).toHaveFocus();
  });
});

describe('error states', () => {
  // enforces: U4
  it('says what happened and offers Try again when the board cannot be read', async () => {
    renderHomeWith([route('GET /tickets', () => fail(500, 'server_error', 'no'))]);
    expect(await screen.findByText('Something went wrong inside mandalia.')).toBeInTheDocument();
    expect(screen.getByText('Your work is safe. The problem has been recorded.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });

  it('reads the board again when Try again is pressed', async () => {
    let first = true;
    const h = renderHomeWith([
      route('GET /tickets', (_r, k) => {
        if (first) {
          first = false;
          return fail(500, 'server_error', 'no');
        }
        return { items: k.state.tickets, next: null };
      }),
    ]);
    await h.user.click(await screen.findByRole('button', { name: 'Try again' }));
    expect(await screen.findByRole('list', { name: 'Asked' })).toBeInTheDocument();
  });

  it('shows the error of Needs you beside a working board', async () => {
    renderHomeWith([route('GET /needs-you', () => fail(503, 'kernel_not_ready', 'no'))]);
    expect(await screen.findByText('mandalia is still starting.')).toBeInTheDocument();
    expect(await screen.findByRole('list', { name: 'Asked' })).toBeInTheDocument();
  });

  it('shows an error in the whole page when mandalia is not answering at all', async () => {
    renderHome({ scenario: 'error:kernel_unreachable' });
    expect((await screen.findAllByText('mandalia is not answering.')).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('button', { name: 'Try again now' }).length).toBeGreaterThan(0);
  });

  it('shows the error when the window is not signed in', async () => {
    renderHome({ scenario: 'notSignedIn' });
    expect((await screen.findAllByText('mandalia did not recognise this window.')).length).toBeGreaterThan(0);
  });
});

describe('the buttons on a failed action on Home', () => {
  it('U4 offers no "Go to Home" on Home without it doing something: it reads the list again', async () => {
    const h = renderHome();
    await ready();
    failing(h.client, 'POST /approvals/{step}/decide', 1, 'not_found', 404);
    await h.user.click(screen.getByRole('button', { name: /^Look at it/ }));
    const before = h.kernel.calls.filter((c) => c.path === '/needs-you').length;
    await h.user.click(screen.getByRole('button', { name: 'Approve' }));
    await h.user.click(within(await screen.findByRole('alert')).getByRole('button', { name: 'Go to Home' }));
    expect(screen.queryByRole('alert')).toBeNull();
    await waitFor(() => {
      expect(h.kernel.calls.filter((c) => c.path === '/needs-you').length).toBeGreaterThan(before);
    });
  });

  it('U6 drops "Try again" for an approval once the person asks for changes instead', async () => {
    const h = renderHome();
    await ready();
    failing(h.client, 'POST /approvals/{step}/decide');
    await h.user.click(screen.getByRole('button', { name: /^Look at it/ }));
    await h.user.click(screen.getByRole('button', { name: 'Approve' }));
    await screen.findByRole('alert');
    await h.user.click(screen.getByRole('button', { name: 'Ask for changes' }));
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

describe('choosing something else around a send on Home', () => {
  it('U6 does not open the note while an approval is on its way', async () => {
    const h = renderHome();
    await ready();
    const approval = held(h.client, 'POST /approvals/{step}/decide');
    await h.user.click(screen.getByRole('button', { name: /^Look at it/ }));
    await h.user.click(screen.getByRole('button', { name: 'Approve' }));
    await h.user.click(screen.getByRole('button', { name: 'Ask for changes' }));
    expect(screen.queryByRole('button', { name: 'Ask for changes' })).toBeInTheDocument();
    act(() => {
      approval.fail();
    });
    expect(await screen.findByRole('alert')).toBeInTheDocument();
  });
});
