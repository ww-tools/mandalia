// The browser stage (spec 07 section 3 "UI", spec 13 section 3): the built bundle, served with the mock kernel, driven in a
// WebKit and a Chromium engine from the pinned Playwright image (`sh build/web.sh browser`).
//
// Tests run side by side, in any order. The one thing they share is the mock kernel and mock setup server that a server
// process holds, so each worker has a server of its own, on its own port (`ports.ts`), and every test is the `test` of
// `kit.ts`, which gives it that address. `--workers` may not ask for more than were started: set the variable instead.
import { availableParallelism } from 'node:os';
import { defineConfig } from '@playwright/test';
import { browserWorkers } from '../scripts/workers.ts';
import { PORT } from './ports.ts';

const workers = browserWorkers(process.env, availableParallelism());

export default defineConfig({
  testDir: '.',
  testMatch: '**/*.spec.ts',
  // Against the real kernel: `real.config.ts`, run by build/e2e.sh.
  testIgnore: 'real.spec.ts',
  outputDir: './results',
  fullyParallel: true,
  // A forgotten `test.only` fails instead of leaving the other tests out.
  forbidOnly: true,
  workers,
  retries: 0,
  timeout: 60_000,
  expect: { timeout: 10_000 },
  reporter: [['list']],
  use: {
    viewport: { width: 1280, height: 800 },
    locale: 'en-GB',
    timezoneId: 'UTC',
    trace: 'off',
  },
  projects: [
    { name: 'chromium', use: { browserName: 'chromium' } },
    { name: 'webkit', use: { browserName: 'webkit' } },
  ],
  webServer: Array.from({ length: workers }, (_, worker) => ({
    command: 'node scripts/serve-mock.mjs',
    cwd: '..',
    env: { PORT: String(PORT + worker) },
    url: `http://localhost:${PORT + worker}/`,
    reuseExistingServer: false,
    timeout: 30_000,
  })),
});
