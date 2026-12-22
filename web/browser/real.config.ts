// The built interface against the real kernel. `build/e2e.sh` runs it in the pinned Playwright image, in the network
// of a kernel it started itself; `web.sh browser` (the mock kernel) does not.
import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: '.',
  testMatch: 'real.spec.ts',
  outputDir: './results',
  workers: 1,
  retries: 0,
  timeout: 100_000,
  // Ends a browser that never answers: nothing else bounds the stage's wait for this run.
  globalTimeout: 110_000,
  expect: { timeout: 60_000 },
  reporter: [['list']],
  use: {
    baseURL: 'http://localhost:7700',
    browserName: 'chromium',
    viewport: { width: 1280, height: 800 },
    locale: 'en-GB',
    timezoneId: 'UTC',
  },
});
