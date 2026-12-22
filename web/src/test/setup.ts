import '@testing-library/jest-dom/vitest';
import { cleanup } from '@testing-library/react';
import { afterEach, beforeEach } from 'vitest';
import { clearCopy } from '../words/index.ts';

// A fixed clock zone and no leftovers between tests.
process.env['TZ'] = 'UTC';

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
