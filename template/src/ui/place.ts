/** Puts an opened popover under what opened it, or above when there is no room, inside the window. */
export function place(opener: Element, popover: HTMLElement): void {
  const at = opener.getBoundingClientRect();
  const box = popover.getBoundingClientRect();
  const below = at.bottom + box.height + 8 < innerHeight;
  popover.style.top = `${below ? at.bottom + 2 : Math.max(8, at.top - box.height - 2)}px`;
  popover.style.left = `${Math.max(8, Math.min(at.right - box.width, innerWidth - box.width - 8))}px`;
}
