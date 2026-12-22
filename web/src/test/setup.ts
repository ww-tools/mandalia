import '@testing-library/jest-dom/vitest';
import { cleanup, configure } from '@testing-library/react';
import { afterEach, beforeEach, expect } from 'vitest';
import { clearCopy } from '../words/index.ts';

// The first render of a file, on a loaded machine, can take longer than the one second a query waits by default.
configure({ asyncUtilTimeout: 5000 });

// A fixed clock zone and no leftovers between tests.
process.env['TZ'] = 'UTC';

// The first view a file draws also pays for loading it; on a busy machine that is more than the library's one second.
// This is only how long a wait may take before it counts as failed (a test still has 15 s).
configure({ asyncUtilTimeout: 5000 });

beforeEach(() => {
  window.localStorage.clear();
  window.sessionStorage.clear();
  clearCopy();
  Object.defineProperty(window, 'matchMedia', {
    writable: true,
    configurable: true,
    value: (query: string): MediaQueryList =>
      ({ matches: false, media: query, onchange: null, addEventListener: () => undefined, removeEventListener: () => undefined, dispatchEvent: () => false }) as unknown as MediaQueryList,
  });
});

// A button that has the keyboard must not be made "disabled" while its action is on the way: the keyboard would drop to
// the page. `Button` has `off` for that. So that a new one is noticed, no test may draw a disabled button at all; one
// that means to (to test what a dialog does with such a button) marks it `data-may-be-disabled`.
const disabled: string[] = [];
function collect(records: MutationRecord[]): void {
  for (const r of records) {
    const nodes = r.type === 'attributes' ? [r.target] : [...r.addedNodes];
    for (const node of nodes) {
      if (!(node instanceof Element)) continue;
      for (const b of [node, ...node.querySelectorAll('button')]) {
        if (b instanceof HTMLButtonElement && b.hasAttribute('disabled') && !b.hasAttribute('data-may-be-disabled')) disabled.push(b.textContent);
      }
    }
  }
}
const watch = new MutationObserver(collect);
watch.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['disabled'] });

afterEach(() => {
  collect(watch.takeRecords());
  cleanup();
  expect(disabled.splice(0), 'buttons made "disabled" (use `off`, which keeps the keyboard)').toEqual([]);
});
