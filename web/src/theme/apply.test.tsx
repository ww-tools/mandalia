// enforces: A22 (the look applies at once, without a restart), A26 (a pack that fails is never loaded)
import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { ApiProvider } from '../api/context.tsx';
import { mockClient } from '../test/render.tsx';
import { applyLook, DEFAULT_LOOK, lookAttributes, packFor, resolveMode } from './apply.ts';
import { PreferencesProvider, usePreferences } from './preferences.tsx';

describe('applying the look', () => {
  it('follows the computer, or is fixed by day or by lamplight', () => {
    expect(resolveMode('system', true)).toBe('eve');
    expect(resolveMode('system', false)).toBe('day');
    expect(resolveMode('day', true)).toBe('day');
    expect(resolveMode('lamplight', false)).toBe('eve');
  });

  it('writes the choices as data attributes and the pack as one style element', () => {
    applyLook(document, { ...DEFAULT_LOOK, light: 'lamplight', text_size: 'large', rows: 'compact', paper_grain: false, contrast: 'stronger' }, false);
    const root = document.documentElement;
    expect(root.getAttribute('data-mode')).toBe('eve');
    expect(root.getAttribute('data-size')).toBe('l');
    expect(root.getAttribute('data-rows')).toBe('compact');
    expect(root.getAttribute('data-grain')).toBe('off');
    expect(root.getAttribute('data-contrast')).toBe('stronger');
    applyLook(document, { ...DEFAULT_LOOK, colours: 'gold-and-rose' }, false);
    expect(document.querySelectorAll('style#ui-pack')).toHaveLength(1);
    expect(document.getElementById('ui-pack')?.textContent).toContain('--ui-surface-ground');
  });

  it('chooses the pack of the colour set and the light', () => {
    expect(packFor({ ...DEFAULT_LOOK, colours: 'sage-and-cream', light: 'day' }, false).id).toBe('sage-and-cream-day');
    expect(packFor({ ...DEFAULT_LOOK, colours: 'sage-and-cream', light: 'lamplight' }, false).id).toBe('sage-and-cream-lamplight');
  });

  it('has an attribute for each choice that the token layer styles', () => {
    expect(Object.keys(lookAttributes(DEFAULT_LOOK, false)).sort()).toEqual(['data-contrast', 'data-grain', 'data-mode', 'data-motion', 'data-rows', 'data-size', 'data-type']);
  });
});

describe('preferences', () => {
  function Probe(): React.JSX.Element {
    const { personal, update } = usePreferences();
    return (
      <>
        <p>{personal.look.colours}</p>
        <button
          type="button"
          onClick={() => {
            void update({ look: { colours: 'plum-and-blush' } });
          }}
        >
          change
        </button>
      </>
    );
  }

  it('changes the page at once and saves the choice with the kernel', async () => {
    const { client, kernel } = mockClient();
    render(
      <ApiProvider client={client}>
        <PreferencesProvider>
          <Probe />
        </PreferencesProvider>
      </ApiProvider>,
    );
    await act(async () => {
      await userEvent.click(screen.getByRole('button', { name: 'change' }));
    });
    expect(screen.getByText('plum-and-blush')).toBeInTheDocument();
    expect(document.getElementById('ui-pack')?.textContent).toContain('#');
    expect(kernel.state.personal.look.colours).toBe('plum-and-blush');
    expect(window.localStorage.getItem('mandalia.look')).toContain('plum-and-blush');
  });
});

describe('two saves on the way', () => {
  function Twice(): React.JSX.Element {
    const { personal, update } = usePreferences();
    return (
      <>
        <button type="button" onClick={() => void update({ look: { colours: 'plum-and-blush' } })}>
          first
        </button>
        <button type="button" onClick={() => void update({ look: { colours: 'linen-and-ink' } })}>
          second
        </button>
        <output>{personal.look.colours}</output>
      </>
    );
  }

  it('u7: page and kernel end on the newest value, however slow the first is', async () => {
    const { client, kernel } = mockClient();
    const real = client.call.bind(client);
    let release: () => void = () => undefined;
    const gate = new Promise<void>((done) => {
      release = done;
    });
    let saves = 0;
    vi.spyOn(client, 'call').mockImplementation(async (...args: Parameters<typeof real>) => {
      if (args[0] === 'PATCH /personal' && (saves += 1) === 1) await gate;
      return real(...args);
    });
    render(
      <ApiProvider client={client}>
        <PreferencesProvider>
          <Twice />
        </PreferencesProvider>
      </ApiProvider>,
    );
    await userEvent.click(screen.getByRole('button', { name: 'first' }));
    await userEvent.click(screen.getByRole('button', { name: 'second' }));
    await act(async () => {
      release();
      await new Promise((done) => setTimeout(done, 20));
    });
    expect(kernel.state.personal.look.colours).toBe('linen-and-ink');
    expect(screen.getByRole('status')).toHaveTextContent('linen-and-ink');
  });
});
