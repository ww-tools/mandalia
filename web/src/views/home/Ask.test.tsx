// Asking for work: typing, the Planner's draft, Start / Change something / Cancel, several requests, a question, a duplicate.
// enforces: U1 (the home part of the no-terminal run: type a request, press Start, answer, approve, pause and resume),
// U4 (each failure says what happened and has its button), U5 (the Planner's question is buttons, recommended marked),
// spec 11-app 4.3
import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { Harness } from '../../test/render.tsx';
import { fail, renderHome, renderHomeWith, route } from './testkit.tsx';

async function ready(): Promise<void> {
  await screen.findByRole('region', { name: 'Needs you' });
  await screen.findByRole('list', { name: 'Asked' });
}

async function ask(h: Harness, text: string): Promise<void> {
  await h.user.type(screen.getByRole('textbox', { name: 'What should be made next?' }), text);
  await h.user.click(screen.getByRole('button', { name: 'Add request' }));
}

describe('the ask box', () => {
  it('is labelled, has a project picker with the projects, and one main button', async () => {
    renderHome();
    await ready();
    expect(screen.getByRole('textbox', { name: 'What should be made next?' })).toHaveAttribute('placeholder', 'Say it in your own words: add a search box to the blog');
    const picker = screen.getByRole('combobox', { name: 'For which project?' });
    expect(within(picker).getAllByRole('option').map((o) => o.textContent)).toEqual(['my-site', 'shop-api', 'docs']);
    expect(screen.getByRole('button', { name: 'Add request' })).toBeInTheDocument();
  });

  it('asks for the project in the top bar, and hides the picker then', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(screen.getByRole('button', { name: 'shop-api' }));
    await waitFor(() => {
      expect(screen.queryByRole('combobox', { name: 'For which project?' })).toBeNull();
    });
    await ask(h, 'Add a gift wrapping option to the checkout page');
    await screen.findByRole('button', { name: 'Start' });
    expect(h.kernel.calls.some((c) => c.path === '/drafts' && JSON.stringify(c.body).includes('shop-api'))).toBe(true);
  });

  it('says what is missing when nothing was typed, and sends nothing', async () => {
    const h = renderHome();
    await ready();
    await h.user.click(screen.getByRole('button', { name: 'Add request' }));
    expect(await screen.findByText('Say what you want made, in a few words.')).toBeInTheDocument();
    expect(h.kernel.state.drafts.size).toBe(0);
  });

  it('can be sent from the keyboard with Enter', async () => {
    const h = renderHome();
    await ready();
    await h.user.type(screen.getByRole('textbox', { name: 'What should be made next?' }), 'Add a dark mode switch to the settings page{Enter}');
    expect(await screen.findByRole('button', { name: 'Start' })).toBeInTheDocument();
  });
});

describe('the draft', () => {
  it('shows the title, a plain summary, done-when sentences, the effort, and three buttons', async () => {
    const h = renderHome();
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    const draft = await screen.findByRole('region', { name: 'The draft' });
    expect(within(draft).getByRole('heading', { level: 2 })).toHaveTextContent('Here is the request');
    expect(within(draft).getByRole('heading', { level: 3 })).toHaveTextContent('Add a dark mode switch to the settings');
    expect(within(draft).getByText('It does what you asked.')).toBeInTheDocument();
    expect(within(draft).getByText('Effort: standard')).toBeInTheDocument();
    expect(within(draft).getAllByRole('button').map((b) => b.textContent)).toEqual(expect.arrayContaining(['Start', 'Change something', 'Cancel']));
  });

  it('keeps the command behind a Details disclosure, never in the sentence', async () => {
    const h = renderHome();
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    const draft = await screen.findByRole('region', { name: 'The draft' });
    const done = within(draft).getByText("All the project's tests still pass.");
    expect(done.textContent).not.toMatch(/npm/);
    const details = within(draft).getByText('Details').closest('details');
    expect(details).not.toBeNull();
    expect(details).not.toHaveAttribute('open');
    expect(within(draft).getByText('npm test')).toBeInTheDocument();
  });

  it('moves focus to the draft so a keyboard user lands on it', async () => {
    const h = renderHome();
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    const draft = await screen.findByRole('region', { name: 'The draft' });
    await waitFor(() => {
      expect(within(draft).getByRole('heading', { level: 2 })).toHaveFocus();
    });
  });

  it('Start files the request, and the board shows it', async () => {
    const h = renderHome();
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    await h.user.click(await screen.findByRole('button', { name: 'Start' }));
    expect(await screen.findByText('Added to the board: Add a dark mode switch to the settings.')).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'The draft' })).toBeNull();
    const asked = screen.getByRole('list', { name: 'Asked' });
    await waitFor(() => {
      expect(within(asked).getByRole('button', { name: /Add a dark mode switch to the settings/ })).toBeInTheDocument();
    });
    expect(screen.getByRole('textbox', { name: 'What should be made next?' })).toHaveValue('');
  });

  it('Cancel throws the draft away', async () => {
    const h = renderHome();
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    const draft = await screen.findByRole('region', { name: 'The draft' });
    await h.user.click(within(draft).getByRole('button', { name: 'Cancel' }));
    await waitFor(() => {
      expect(screen.queryByRole('region', { name: 'The draft' })).toBeNull();
    });
    expect(h.kernel.state.drafts.size).toBe(0);
    expect(h.kernel.state.tickets.some((x) => x.title.startsWith('Add a dark mode'))).toBe(false);
  });

  it('Change something reopens the box with the draft as context, and updates the draft', async () => {
    const h = renderHome();
    await ready();
    await ask(h, 'Add a dark mode switch');
    await h.user.click(await screen.findByRole('button', { name: 'Change something' }));
    const box = screen.getByRole('textbox', { name: 'What should be different?' });
    expect(box).toHaveValue('Add a dark mode switch');
    expect(screen.queryByRole('region', { name: 'The draft' })).toBeNull();
    await h.user.type(box, ' and remember the choice');
    await h.user.click(screen.getByRole('button', { name: 'Update the draft' }));
    const draft = await screen.findByRole('region', { name: 'The draft' });
    expect(within(draft).getByRole('heading', { level: 3 })).toHaveTextContent('Add a dark mode switch and remember the');
    expect(h.kernel.state.drafts.size).toBe(1);
  });

  it('lets the person leave the changing without changing anything', async () => {
    const h = renderHome();
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    await h.user.click(await screen.findByRole('button', { name: 'Change something' }));
    await h.user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(await screen.findByRole('region', { name: 'The draft' })).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'What should be made next?' })).toBeInTheDocument();
  });

  it('an oversized request is several requests, in order, started together', async () => {
    const h = renderHome();
    await ready();
    await ask(h, 'Add a contact page, add a tag page, and then add an archive by month');
    const draft = await screen.findByRole('region', { name: 'The draft' });
    expect(within(draft).getByRole('heading', { level: 2 })).toHaveTextContent('This is bigger than one change, so it is three requests, in order');
    const items = within(draft).getAllByRole('listitem').filter((li) => li.className.includes('home-draft__request'));
    expect(items).toHaveLength(3);
    expect(items[0]).toHaveTextContent('Request 1');
    expect(items[2]).toHaveTextContent('Request 3');
    await h.user.click(within(draft).getByRole('button', { name: 'Start' }));
    expect(await screen.findByText(/Added three requests to the board, in order\./)).toBeInTheDocument();
    expect(h.kernel.state.tickets.filter((x) => x.stage === 'asked').length).toBeGreaterThanOrEqual(3);
  });

  // enforces: U5
  it('a vague request gets the question that would settle it, as buttons with the recommended one marked', async () => {
    const h = renderHome();
    await ready();
    await ask(h, 'Make it nicer');
    const draft = await screen.findByRole('region', { name: 'The draft' });
    expect(within(draft).getByRole('heading', { level: 2 })).toHaveTextContent('The Planner needs one answer before it can write this request.');
    const group = within(draft).getByRole('group', { name: 'What should be better about it?' });
    expect(within(group).getAllByRole('button').map((b) => b.textContent)).toEqual(['How it looks', 'How fast it is', 'Something else']);
    expect(within(group).getByText('Recommended')).toBeInTheDocument();
    expect(within(draft).getByText('If you do nothing, no request is made.')).toBeInTheDocument();
    await h.user.click(within(group).getByRole('button', { name: 'How it looks' }));
    const next = await screen.findByRole('button', { name: 'Start' });
    expect(next).toBeInTheDocument();
    expect(screen.queryByRole('group', { name: 'What should be better about it?' })).toBeNull();
  });

  it('a request that repeats an open one says so, and points at it instead of adding it again', async () => {
    const h = renderHome();
    await ready();
    await h.user.selectOptions(screen.getByRole('combobox', { name: 'For which project?' }), 'shop-api');
    await ask(h, 'Refund endpoint for orders');
    const draft = await screen.findByRole('region', { name: 'The draft' });
    expect(within(draft).getByRole('heading', { level: 2 })).toHaveTextContent('That is already on the board as Refund endpoint. Nothing was added.');
    expect(within(draft).queryByRole('button', { name: 'Start' })).toBeNull();
    await h.user.click(within(draft).getByRole('button', { name: 'Show that request' }));
    expect(await screen.findByTestId('elsewhere')).toHaveTextContent('/requests/SHOP-17');
  });

  it('shows the Planner as reading while a draft is still being written, then the draft', async () => {
    let reads = 0;
    const h = renderHomeWith([
      route('POST /drafts', (r, k) => ({ id: 'DR-9', project: r.body.project, text: r.body.text, created_at: k.state.now.toISOString(), state: 'drafting' as const })),
      route('GET /drafts/{id}', (_r, k) => {
        reads += 1;
        return {
          id: 'DR-9',
          project: 'my-site',
          text: 'x',
          created_at: k.state.now.toISOString(),
          state: 'ready' as const,
          duplicate_of: null,
          requests: [{ order: 1, title: 'Done reading', summary: 'It is read.', done_when: [], effort: 'small' as const }],
        };
      }),
    ]);
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    expect(await screen.findByText('The Planner is reading your words.')).toBeInTheDocument();
    expect(await screen.findByText('Done reading', undefined, { timeout: 3000 })).toBeInTheDocument();
    expect(reads).toBeGreaterThan(0);
  });
});

describe('when asking goes wrong', () => {
  // enforces: U4
  it('says what happened when the Planner could not read it, with a button to try again', async () => {
    const h = renderHome({ scenario: 'intakeFails' });
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('The Planner could not turn that into a request.');
    expect(alert).toHaveTextContent('Nothing was added.');
    expect(within(alert).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'What should be made next?' })).toHaveValue('Add a dark mode switch to the settings page');
  });

  it('shows a draft that failed with its own error, and the button to try again', async () => {
    const h = renderHomeWith([
      route('POST /drafts', (r, k) => ({
        id: 'DR-8',
        project: r.body.project,
        text: r.body.text,
        created_at: k.state.now.toISOString(),
        state: 'failed' as const,
        error: { code: 'draft_failed', message: 'The Planner gave up.' },
      })),
    ]);
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('The Planner could not turn that into a request.');
    expect(within(alert).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });

  it('keeps the draft when Start fails, and says what to do when work is paused', async () => {
    const h = renderHomeWith([route('POST /drafts/{id}/start', () => fail(409, 'paused', 'paused'))]);
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    await h.user.click(await screen.findByRole('button', { name: 'Start' }));
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('All work is paused.');
    expect(screen.getByRole('region', { name: 'The draft' })).toBeInTheDocument();
    await h.user.click(within(alert).getByRole('button', { name: 'Resume' }));
    await waitFor(() => {
      expect(screen.queryByRole('alert')).toBeNull();
    });
    expect(h.kernel.state.paused).toBe(false);
  });

  it('keeps the words when the kernel cannot be reached', async () => {
    const h = renderHomeWith([route('POST /drafts', () => fail(503, 'kernel_unreachable', 'down'))]);
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('mandalia is not answering.');
    expect(screen.getByRole('textbox', { name: 'What should be made next?' })).toHaveValue('Add a dark mode switch to the settings page');
  });
});

// enforces: U1
describe('the home part of the no-terminal run', () => {
  it('types a request, presses Start, answers a question, sees it published, pauses and resumes, with buttons only', async () => {
    const h = renderHome();
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    await h.user.click(await screen.findByRole('button', { name: 'Start' }));
    await screen.findByText(/Added to the board/);

    await h.user.click(screen.getByRole('button', { name: /^Answer/ }));
    await h.user.click(await screen.findByRole('button', { name: 'US dollars' }));
    await waitFor(() => {
      expect(screen.queryByRole('button', { name: 'US dollars' })).toBeNull();
    });

    await h.user.click(screen.getByRole('button', { name: /^Look at it/ }));
    await h.user.click(screen.getByRole('button', { name: 'Approve' }));
    const done = await screen.findByRole('list', { name: 'Done today' });
    await waitFor(() => {
      expect(within(done).getByRole('button', { name: /New header colours/ })).toBeInTheDocument();
    });

    await h.user.click(screen.getByRole('button', { name: 'Pause all work' }));
    expect(await screen.findByRole('region', { name: 'All work is paused.' })).toBeInTheDocument();
    await h.user.click(within(screen.getByRole('region', { name: 'All work is paused.' })).getByRole('button', { name: 'Resume' }));
    await waitFor(() => {
      expect(screen.queryByRole('region', { name: 'All work is paused.' })).toBeNull();
    });
  });
});

describe('review fixes', () => {
  // enforces: U4
  it('offers a working Try again when reading a draft in progress fails, and then shows the draft', async () => {
    let reads = 0;
    const h = renderHomeWith([
      route('POST /drafts', (r, k) => ({ id: 'DR-7', project: r.body.project, text: r.body.text, created_at: k.state.now.toISOString(), state: 'drafting' as const })),
      route('GET /drafts/{id}', (_r, k) => {
        reads += 1;
        if (reads === 1) return fail(500, 'internal', 'broke');
        return { id: 'DR-7', project: 'my-site', text: 'x', created_at: k.state.now.toISOString(), state: 'ready' as const, duplicate_of: null, requests: [{ order: 1, title: 'Read again', summary: 'It is read.', done_when: [], effort: 'small' as const }] };
      }),
    ]);
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    const alert = await screen.findByRole('alert', undefined, { timeout: 3000 });
    await h.user.click(within(alert).getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Read again', undefined, { timeout: 3000 })).toBeInTheDocument();
  });

  it('starts a request once even when Start is pressed twice', async () => {
    const h = renderHome();
    await ready();
    await ask(h, 'Add a dark mode switch to the settings page');
    const start = await screen.findByRole('button', { name: 'Start' });
    await h.user.dblClick(start);
    await screen.findByText(/Added to the board/);
    expect(h.kernel.calls.filter((c) => c.path.endsWith('/start')).length).toBe(1);
  });
});
