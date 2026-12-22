import '@testing-library/jest-dom/vitest';
import { cleanup, configure } from '@testing-library/react';
import { afterEach, beforeEach } from 'vitest';
import { clearCopy } from '../words/index.ts';

// A fixed clock zone and no leftovers between tests.
process.env['TZ'] = 'UTC';

// A first page on a busy computer can take longer to show than the library's one second. Waiting longer
// changes nothing that is asserted; the test's own limit (vite.config.ts) still ends one that hangs.
configure({ asyncUtilTimeout: 5000 });

beforeEach(() => {
  window.localStorage.clear();
  clearCopy();
  Object.defineProperty(window, 'matchMedia', {
    writable: true,
    configurable: true,
    value: (query: string): MediaQueryList =>
      ({ matches: false, media: query, onchange: null, addEventListener: () => undefined, removeEventListener: () => undefined, dispatchEvent: () => false }) as unknown as MediaQueryList,
  });
});

afterEach(() => {
  cleanup();
});
