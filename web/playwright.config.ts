import { defineConfig } from "@playwright/test";

// Every test sets up the made-up world of its server for itself, so each worker has a server of its own.
// As many as a step has processors: with a third, tests ran into their time limit on a busy computer.
// The design tests mostly wait for a page to fall silent, so `check` gives those more.
const WORKERS = Number(process.env.WORKERS ?? 2);
const at = (worker: number) => `http://localhost:${7799 - worker}`;

export default defineConfig({
  testDir: "tests/browser",
  // Petal lies beside web/, in ../vendor, and has no packages of its own: its parts take React from here.
  tsconfig: "./tsconfig.playwright.json",
  workers: WORKERS,
  // Tests of one file run beside each other too: one file that waits a lot kept a worker for over a minute.
  fullyParallel: true,
  timeout: 20_000,
  // A busy computer needs more than the usual 5 seconds for a page's first answer.
  expect: { timeout: 10_000 },
  // One failed stage makes the whole check run twice, for which a step has no time: a failed test is tried once more by itself.
  retries: 1,
  use: { baseURL: at(Number(process.env.TEST_PARALLEL_INDEX ?? 0)), viewport: { width: 1280, height: 800 } },
  webServer: Array.from({ length: WORKERS }, (_, worker) => ({
    command: "node tests/mock/server.ts",
    env: { PORT: new URL(at(worker)).port },
    url: `${at(worker)}/api/v1/state`,
    reuseExistingServer: false,
  })),
});
