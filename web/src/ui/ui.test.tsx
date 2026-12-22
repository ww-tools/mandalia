// Every shared primitive: what it shows, and how it behaves from the keyboard.
// enforces: A21/A26 (44 px controls, visible focus, state in words), U4 (empty and error states), U5 (questions are buttons),
// U6 (a destructive step names what is lost), S8 (credentials are write-only)
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { ApiRequestError } from '../api/errors.ts';
import { renderWithApi } from '../test/render.tsx';
import { Button, Choice, ConfirmDialog, Dialog, EmptyState, Entry, ErrorState, Field, FolderList, Loading, MaskedField, Meter, RuledList, Tabs } from './index.ts';

describe('Button', () => {
  it('u4: when off, keeps the keyboard, says so, and neither calls nor sends its form', async () => {
    const onClick = vi.fn();
    const onSubmit = vi.fn();
    render(
      <form
        onSubmit={(e) => {
          e.preventDefault();
          onSubmit();
        }}
      >
        <input aria-label="Name" />
        <Button type="submit" off onClick={onClick}>
          Send
        </Button>
      </form>,
    );
    const b = screen.getByRole('button', { name: 'Send' });
    await userEvent.type(screen.getByRole('textbox'), 'x{Enter}');
    b.focus();
    await userEvent.keyboard('{Enter} ');
    await userEvent.click(b);
    expect(b).toHaveFocus();
    expect(b).toHaveAttribute('aria-disabled', 'true');
    expect(onClick).not.toHaveBeenCalled();
    expect(onSubmit).not.toHaveBeenCalled();
  });
  it('is a real button that does nothing by itself and calls onClick', async () => {
    const onClick = vi.fn();
    render(<Button onClick={onClick}>Approve</Button>);
    const b = screen.getByRole('button', { name: 'Approve' });
    expect(b).toHaveAttribute('type', 'button');
    await userEvent.click(b);
    expect(onClick).toHaveBeenCalledTimes(1);
  });
  it('works from the keyboard, with Enter and Space', async () => {
    const onClick = vi.fn();
    render(<Button onClick={onClick}>Go</Button>);
    await userEvent.tab();
    expect(screen.getByRole('button', { name: 'Go' })).toHaveFocus();
    await userEvent.keyboard('{Enter}');
    await userEvent.keyboard(' ');
    expect(onClick).toHaveBeenCalledTimes(2);
  });
  it('has a class for each of its three looks', () => {
    render(
      <>
        <Button variant="main">a</Button>
        <Button variant="second">b</Button>
        <Button variant="text">c</Button>
      </>,
    );
    expect(screen.getByText('a')).toHaveClass('ui-btn--main');
    expect(screen.getByText('b')).toHaveClass('ui-btn--second');
    expect(screen.getByText('c')).toHaveClass('ui-btn--text');
  });
});

describe('Field', () => {
  it('ties the label, the help and the error to the control', () => {
    render(<Field label="Name" help="Shown at the top." error="Too long." defaultValue="x" />);
    const input = screen.getByLabelText('Name');
    expect(input).toHaveAccessibleDescription('Shown at the top. Too long.');
    expect(input).toBeInvalid();
    expect(screen.getByRole('alert')).toHaveTextContent('Too long.');
  });
  it('takes typing', async () => {
    const onChange = vi.fn();
    render(<Field label="Name" onChange={onChange} />);
    await userEvent.type(screen.getByLabelText('Name'), 'ab');
    expect(onChange).toHaveBeenCalledTimes(2);
  });
  it('can be a text area', () => {
    render(<Field label="Say more" multiline />);
    expect(screen.getByLabelText('Say more').tagName).toBe('TEXTAREA');
  });
});

describe('Choice', () => {
  const options = [
    { id: 'usd', label: 'US dollars', recommended: true, effect: 'Prices stay in dollars.' },
    { id: 'eur', label: 'Euros', effect: 'Prices change to euros.' },
  ];
  it('answers a question with buttons, marks the recommended one in words, and reads out the effect', async () => {
    const onPick = vi.fn();
    render(<Choice label="Which currency?" options={options} onPick={onPick} ifNothing={{ label: 'US dollars are used', on: 'Thursday' }} />);
    expect(screen.getByRole('group', { name: 'Which currency?' })).toBeInTheDocument();
    expect(screen.getByText('Recommended')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'US dollars' })).toHaveAccessibleDescription('Prices stay in dollars.');
    expect(screen.getByText('If you do nothing, US dollars are used on Thursday.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Euros' }));
    expect(onPick).toHaveBeenCalledWith('eur');
  });
});

describe('RuledList and Entry', () => {
  it('is a list of entries, each a button when it can be opened', async () => {
    const onClick = vi.fn();
    render(
      <RuledList label="Your requests">
        <Entry title="New header colours" detail="my-site" onClick={onClick} />
        <Entry title="Search index for the docs" state="stuck" detail="docs, 14 min" />
        <Entry title="Which currency should prices be shown in?" state="needs_you" />
      </RuledList>,
    );
    const list = screen.getByRole('list', { name: 'Your requests' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(3);
    await userEvent.click(screen.getByRole('button', { name: /New header colours/ }));
    expect(onClick).toHaveBeenCalled();
    expect(screen.getAllByRole('button')).toHaveLength(1);
  });
  it('says Stuck and Needs you in words, never by sign or colour alone', () => {
    render(
      <RuledList label="x">
        <Entry title="a" state="stuck" />
        <Entry title="b" state="needs_you" />
      </RuledList>,
    );
    expect(screen.getByText('Stuck')).toBeInTheDocument();
    expect(screen.getByText('Needs you')).toBeInTheDocument();
    for (const svg of document.querySelectorAll('svg')) expect(svg).toHaveAttribute('aria-hidden', 'true');
  });
  it('shows which entry is open', () => {
    render(
      <RuledList label="x">
        <Entry title="a" onClick={() => undefined} selected />
      </RuledList>,
    );
    expect(screen.getByRole('button', { name: 'a' })).toHaveAttribute('aria-pressed', 'true');
  });
});

describe('Tabs', () => {
  function Wrapper(): React.JSX.Element {
    const [v, setV] = useState('all');
    return <Tabs label="Show" value={v} onChange={setV} items={[{ id: 'all', label: 'All' }, { id: 'a', label: 'Alpha' }, { id: 'b', label: 'Beta' }]} />;
  }
  it('marks the chosen one and changes it on click', async () => {
    render(<Wrapper />);
    expect(screen.getByRole('button', { name: 'All' })).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(screen.getByRole('button', { name: 'Beta' }));
    expect(screen.getByRole('button', { name: 'Beta' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'All' })).toHaveAttribute('aria-pressed', 'false');
  });
  it('moves focus with the arrow keys, wrapping round, and Home and End', async () => {
    render(<Wrapper />);
    screen.getByRole('button', { name: 'All' }).focus();
    await userEvent.keyboard('{ArrowRight}');
    expect(screen.getByRole('button', { name: 'Alpha' })).toHaveFocus();
    await userEvent.keyboard('{End}');
    expect(screen.getByRole('button', { name: 'Beta' })).toHaveFocus();
    await userEvent.keyboard('{ArrowRight}');
    expect(screen.getByRole('button', { name: 'All' })).toHaveFocus();
    await userEvent.keyboard('{ArrowLeft}');
    expect(screen.getByRole('button', { name: 'Beta' })).toHaveFocus();
    await userEvent.keyboard('{Home}');
    expect(screen.getByRole('button', { name: 'All' })).toHaveFocus();
  });
});

describe('Dialog', () => {
  it('moves focus in, keeps Tab inside, closes on Escape and gives focus back', async () => {
    const onClose = vi.fn();
    function Host(): React.JSX.Element {
      const [open, setOpen] = useState(false);
      return (
        <>
          <button
            type="button"
            onClick={() => {
              setOpen(true);
            }}
          >
            Open
          </button>
          {open && (
            <Dialog
              title="Pick"
              onClose={() => {
                onClose();
                setOpen(false);
              }}
              actions={
                <>
                  <Button>One</Button>
                  <Button>Two</Button>
                </>
              }
            >
              <p>Words</p>
            </Dialog>
          )}
        </>
      );
    }
    render(<Host />);
    await userEvent.click(screen.getByRole('button', { name: 'Open' }));
    const dialog = screen.getByRole('dialog', { name: 'Pick' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByRole('button', { name: 'One' })).toHaveFocus();
    await userEvent.tab();
    expect(screen.getByRole('button', { name: 'Two' })).toHaveFocus();
    await userEvent.tab();
    expect(screen.getByRole('button', { name: 'One' })).toHaveFocus();
    await userEvent.tab({ shift: true });
    expect(screen.getByRole('button', { name: 'Two' })).toHaveFocus();
    await userEvent.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalled();
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByRole('button', { name: 'Open' })).toHaveFocus();
  });
});

describe('ConfirmDialog', () => {
  it('names what will be lost, focuses the safe choice, and asks once', async () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();
    render(<ConfirmDialog title="Remove my-site?" lose="The project is removed from mandalia. Its folder stays where it is." confirmLabel="Remove it" onConfirm={onConfirm} onCancel={onCancel} />);
    expect(screen.getByText(/Its folder stays where it is/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Cancel' })).toHaveFocus();
    await userEvent.keyboard('{Enter}');
    expect(onCancel).toHaveBeenCalledTimes(1);
    expect(onConfirm).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole('button', { name: 'Remove it' }));
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });
});

describe('EmptyState', () => {
  it('says what to do first and has one button for it', async () => {
    const onClick = vi.fn();
    render(<EmptyState sentence="Nothing is waiting. Add your first project." action={{ label: 'Add a project', onClick }} />);
    expect(screen.getAllByRole('button')).toHaveLength(1);
    await userEvent.click(screen.getByRole('button', { name: 'Add a project' }));
    expect(onClick).toHaveBeenCalled();
  });
});

describe('ErrorState and Loading', () => {
  it('says what happened, what it means, and offers the fix', async () => {
    const onRetry = vi.fn();
    render(<ErrorState error={new ApiRequestError(503, { code: 'kernel_unreachable', message: 'no answer' })} onRetry={onRetry} />);
    expect(screen.getByRole('alert')).toBeInTheDocument();
    expect(screen.getByText('mandalia is not answering.')).toBeInTheDocument();
    expect(screen.getByText(/keeps going/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Try again now' }));
    expect(onRetry).toHaveBeenCalled();
  });
  it('uses a specific handler for a specific fix', async () => {
    const resume = vi.fn();
    render(<ErrorState error={new ApiRequestError(409, { code: 'paused', message: 'x' })} handlers={{ resume }} />);
    await userEvent.click(screen.getByRole('button', { name: 'Resume' }));
    expect(resume).toHaveBeenCalled();
  });
  it('shows anything thrown as an unexpected problem, with a way out', () => {
    render(<ErrorState error={new Error('boom')} onRetry={() => undefined} />);
    expect(screen.getByRole('alert')).toBeInTheDocument();
    expect(screen.getByRole('heading')).not.toHaveTextContent('');
  });
  it('shows a loading line that assistive technology announces', () => {
    render(<Loading />);
    expect(screen.getByRole('status')).toHaveTextContent('Loading.');
  });
});

describe('Meter', () => {
  it('says the same thing in words as in the bar', () => {
    render(<Meter label="AI provider, this week" percent={62} resets="Friday" />);
    expect(screen.getByRole('meter', { name: 'AI provider, this week' })).toHaveAttribute('aria-valuenow', '62');
    expect(screen.getAllByText('62 percent used').length).toBeGreaterThan(0);
    expect(screen.getByText('Resets Friday.')).toBeInTheDocument();
  });
  it('says so when the provider does not say', () => {
    render(<Meter label="x" percent={null} />);
    expect(screen.queryByRole('meter')).toBeNull();
    expect(screen.getByText('The provider does not say how much is used.')).toBeInTheDocument();
  });
  it('keeps the bar between 0 and 100', () => {
    render(<Meter label="x" percent={140} />);
    expect(screen.getByRole('meter')).toHaveAttribute('aria-valuenow', '100');
  });
});

describe('MaskedField', () => {
  it('is write-only: it saves what is typed, forgets it, and then only says it is stored', async () => {
    const onSave = vi.fn().mockResolvedValue(undefined);
    render(<MaskedField label="AI provider key" isSet={false} saveLabel="Save" onSave={onSave} />);
    const input = screen.getByLabelText('AI provider key');
    expect(input).toHaveAttribute('type', 'password');
    expect(input).toHaveAttribute('autocomplete', 'off');
    await userEvent.type(input, 'sk-test-value{Enter}');
    await waitFor(() => {
      expect(onSave).toHaveBeenCalledWith('sk-test-value');
    });
    await screen.findByText('Stored. The value is never shown again.');
    expect(document.body.innerHTML).not.toContain('sk-test-value');
    await userEvent.click(screen.getByRole('button', { name: 'Replace' }));
    expect(screen.getByLabelText('AI provider key')).toHaveValue('');
  });
  it('starts as stored when a value is set, and can be left alone', async () => {
    render(<MaskedField label="Key" isSet saveLabel="Save" onSave={() => Promise.resolve()} />);
    expect(screen.getByText('Stored. The value is never shown again.')).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Replace' }));
    await userEvent.click(screen.getByRole('button', { name: 'Keep the stored one' }));
    expect(screen.getByText('Stored. The value is never shown again.')).toBeInTheDocument();
  });
  it('keeps the field open and shows the error when saving fails', async () => {
    render(<MaskedField label="Key" isSet={false} saveLabel="Save" error="The provider did not accept it." onSave={() => Promise.reject(new Error('no'))} />);
    await userEvent.type(screen.getByLabelText('Key'), 'abc{Enter}');
    expect(await screen.findByRole('alert')).toHaveTextContent('The provider did not accept it.');
    expect(screen.getByLabelText('Key')).toHaveValue('');
  });
});

describe('FolderList', () => {
  it('lists names of folders from the kernel, opens one, goes up, and uses the one chosen', async () => {
    const onUse = vi.fn();
    const { user } = renderWithApi(<FolderList onUse={onUse} />);
    await user.click(await screen.findByRole('button', { name: 'Open Your folder' }));
    await user.click(await screen.findByRole('button', { name: 'Open code' }));
    expect(await screen.findByText('You are in C:\\Users\\you\\code.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open my-site' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Up one folder' }));
    expect(await screen.findByText('You are in C:\\Users\\you.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Open code' }));
    await user.click(await screen.findByRole('button', { name: 'Use this folder' }));
    expect(onUse).toHaveBeenCalledWith('C:\\Users\\you\\code');
  });
  it('says so when a folder has none inside', async () => {
    const { user } = renderWithApi(<FolderList start="C:\Users\you\Desktop" onUse={() => undefined} />);
    expect(await screen.findByText('There are no folders here.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Use this folder' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Up one folder' }));
    expect(await screen.findByRole('button', { name: 'Open Documents' })).toBeInTheDocument();
  });
  it('shows an error with a way to try again when the kernel does not answer', async () => {
    const { kernel } = renderWithApi(<FolderList onUse={() => undefined} />, { scenario: 'error:server_error' });
    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(kernel.calls.length).toBeGreaterThan(0);
  });
});

describe('Entry that opens', () => {
  it('says expanded, not pressed, when it opens more detail', () => {
    render(
      <RuledList label="x">
        <Entry title="a" onClick={() => undefined} selected opens />
      </RuledList>,
    );
    const b = screen.getByRole('button', { name: 'a' });
    expect(b).toHaveAttribute('aria-expanded', 'true');
    expect(b).not.toHaveAttribute('aria-pressed');
  });
});

describe('A dialog with a button that cannot be used', () => {
  it('keeps Tab inside all the same', async () => {
    const user = userEvent.setup();
    render(
      <Dialog title="Pick" onClose={() => undefined}>
        <button type="button" disabled data-may-be-disabled="">
          Not ready
        </button>
        <button type="button">Ready</button>
      </Dialog>,
    );
    expect(screen.getByRole('button', { name: 'Ready' })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole('button', { name: 'Ready' })).toHaveFocus();
    await user.tab({ shift: true });
    expect(screen.getByRole('button', { name: 'Ready' })).toHaveFocus();
  });
});

describe('a secret field pressed twice', () => {
  it('sends the value once while the first send is on its way', async () => {
    const onSave = vi.fn(() => new Promise<void>(() => undefined));
    const h = renderWithApi(<MaskedField label="Key" isSet={false} saveLabel="Save" onSave={onSave} />);
    await h.user.type(screen.getByLabelText('Key'), 'canary{Enter}{Enter}');
    await h.user.dblClick(screen.getByRole('button', { name: 'Save' }));
    expect(onSave).toHaveBeenCalledTimes(1);
  });
});
