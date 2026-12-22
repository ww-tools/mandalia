// enforces: U4 (every screen says what to do), U5 (choices are buttons), A26 (state is a sign and words, never colour alone),
// spec 10 section 3.7: the choices apply to the setup pages at once, with no restart and no confirmation.
import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderSetup } from './test-harness.tsx';

describe('Make it yours', () => {
  it('is filled in already, with the suggested name and the default look chosen', async () => {
    renderSetup({ at: '/setup/look' });
    await screen.findByRole('heading', { level: 1, name: 'Make it yours' });
    expect(screen.getByLabelText(/What should mandalia call you\?/)).toHaveValue('Wren');
    expect(screen.getByRole('button', { name: 'Pink and cream' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'Follow my computer' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'Regular' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: /Soft and bookish/ })).toHaveAttribute('aria-pressed', 'true');
  });

  it('applies a choice to the page at once, without asking', async () => {
    const { user } = renderSetup({ at: '/setup/look' });
    await screen.findByRole('heading', { level: 1, name: 'Make it yours' });
    await user.click(screen.getByRole('button', { name: 'Plum and blush' }));
    expect(document.documentElement.getAttribute('data-pack')).toBe('plum-and-blush-day');
    expect(screen.getByRole('button', { name: 'Plum and blush' })).toHaveAttribute('aria-pressed', 'true');
    await user.click(screen.getByRole('button', { name: 'By lamplight' }));
    expect(document.documentElement.getAttribute('data-mode')).toBe('eve');
    await user.click(screen.getByRole('button', { name: 'Largest' }));
    expect(document.documentElement.getAttribute('data-size')).toBe('xl');
    await user.click(screen.getByRole('button', { name: /Round and friendly/ }));
    expect(document.documentElement.getAttribute('data-type')).toBe('round');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('shows the name in the preview as plain text, and an empty name gives a greeting without one', async () => {
    const { user } = renderSetup({ at: '/setup/look' });
    await screen.findByRole('heading', { level: 1, name: 'Make it yours' });
    const preview = screen.getByRole('complementary', { name: 'How it will look' });
    expect(within(preview).getByText(/^Good (morning|afternoon|evening), Wren\.$/)).toBeInTheDocument();
    const name = screen.getByLabelText(/What should mandalia call you\?/);
    await user.clear(name);
    await user.type(name, '<b>Ana</b>');
    expect(within(preview).getByText(/, <b>Ana<\/b>\.$/)).toBeInTheDocument();
    expect(preview.querySelector('b')).toBeNull();
    await user.clear(name);
    expect(within(preview).getByText(/^Good (morning|afternoon|evening)\.$/)).toBeInTheDocument();
  });

  it('shows the needs-you box and a line of Activity, with "Stuck" in words', async () => {
    renderSetup({ at: '/setup/look' });
    await screen.findByRole('heading', { level: 1, name: 'Make it yours' });
    const preview = screen.getByRole('complementary', { name: 'How it will look' });
    expect(within(preview).getByText('One thing is waiting for you')).toBeInTheDocument();
    expect(within(preview).getByText('Waiting for your yes.')).toBeInTheDocument();
    expect(within(preview).getByText('Stuck')).toBeInTheDocument();
  });

  it('hides the "later in Settings" list at the two largest sizes', async () => {
    const { user } = renderSetup({ at: '/setup/look' });
    await screen.findByRole('heading', { level: 1, name: 'Make it yours' });
    expect(screen.getByText('More to make yours, later in Settings')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Large' }));
    expect(screen.queryByText('More to make yours, later in Settings')).toBeNull();
  });

  it('puts the suggestions back and goes on when "Keep the suggestions" is pressed', async () => {
    const { user } = renderSetup({ at: '/setup/look' });
    await screen.findByRole('heading', { level: 1, name: 'Make it yours' });
    await user.click(screen.getByRole('button', { name: 'Linen and ink' }));
    await user.click(screen.getByRole('button', { name: 'Keep the suggestions' }));
    await screen.findByRole('heading', { level: 1, name: 'Where should things go?' });
    expect(document.documentElement.getAttribute('data-pack')).toBe('pink-and-cream-day');
  });

  it('keeps the choice when "Next: where things go" is pressed', async () => {
    const { user } = renderSetup({ at: '/setup/look' });
    await screen.findByRole('heading', { level: 1, name: 'Make it yours' });
    await user.click(screen.getByRole('button', { name: 'Sage and cream' }));
    await user.click(screen.getByRole('button', { name: 'Next: where things go' }));
    await screen.findByRole('heading', { level: 1, name: 'Where should things go?' });
    expect(document.documentElement.getAttribute('data-pack')).toBe('sage-and-cream-day');
  });

  it('can be used with the keyboard alone', async () => {
    const { user } = renderSetup({ at: '/setup/look' });
    await screen.findByRole('heading', { level: 1, name: 'Make it yours' });
    screen.getByRole('button', { name: 'Gold and rose' }).focus();
    await user.keyboard('{Enter}');
    expect(screen.getByRole('button', { name: 'Gold and rose' })).toHaveAttribute('aria-pressed', 'true');
    await user.tab();
    expect(screen.getByRole('button', { name: 'Strawberries and cream' })).toHaveFocus();
    await user.keyboard(' ');
    expect(screen.getByRole('button', { name: 'Strawberries and cream' })).toHaveAttribute('aria-pressed', 'true');
  });
});
