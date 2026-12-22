// enforces: A26 (the mark takes its colours from the pack; the small size is the fallback recorded in README.md)
import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { StateSign, NeedsYouSign, StuckSign } from '../signs/index.tsx';
import { PeonyMark, SMALL_BELOW_PX, SMALL_VARIANT } from './PeonyMark.tsx';

describe('PeonyMark', () => {
  it('is an image with a name, at the size asked', () => {
    render(<PeonyMark size={44} />);
    const svg = screen.getByRole('img', { name: 'mandalia' });
    expect(svg).toHaveAttribute('width', '44');
    expect(svg).toHaveAttribute('height', '44');
  });
  it('draws the ink wash at 32 px and up, and the fallback below', () => {
    const { container, rerender } = render(<PeonyMark size={SMALL_BELOW_PX} />);
    expect(container.querySelector('svg')).toHaveClass('mk-a1');
    rerender(<PeonyMark size={SMALL_BELOW_PX - 1} />);
    expect(container.querySelector('svg')).toHaveClass(`mk-${SMALL_VARIANT}`);
    expect(SMALL_VARIANT).toBe('a4');
  });
  it('can draw each of the three drawings', () => {
    for (const v of ['a1', 'a2', 'a4'] as const) {
      const { container, unmount } = render(<PeonyMark variant={v} />);
      expect(container.querySelectorAll('path, circle').length).toBeGreaterThan(20);
      unmount();
    }
  });
  it('uses no literal colour: every fill comes from a class', () => {
    const { container } = render(<PeonyMark variant="a1" />);
    for (const el of container.querySelectorAll('[fill]')) expect(el.getAttribute('fill')).toBe('none');
    expect(container.innerHTML).not.toMatch(/#[0-9a-f]{3,6}\b/i);
  });
  it('gives two marks on one page their own filter ids', () => {
    const { container } = render(
      <>
        <PeonyMark variant="a1" />
        <PeonyMark variant="a1" />
      </>,
    );
    const ids = [...container.querySelectorAll('filter')].map((f) => f.id);
    expect(new Set(ids).size).toBe(ids.length);
  });
});

describe('signs', () => {
  it('are drawn, hidden from assistive technology, and take their colour from the pack', () => {
    const { container } = render(
      <>
        <NeedsYouSign />
        <StuckSign />
        <StateSign kind="ok" />
        <StateSign kind="later" />
      </>,
    );
    const svgs = container.querySelectorAll('svg');
    expect(svgs).toHaveLength(4);
    for (const s of svgs) expect(s).toHaveAttribute('aria-hidden', 'true');
    expect(container.innerHTML).toContain('var(--ui-status-warn)');
    expect(container.innerHTML).toContain('var(--ui-status-info)');
  });
});
