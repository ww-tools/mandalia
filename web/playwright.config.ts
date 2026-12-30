import { defineConfig } from "@playwright/test";

// Every test sets up the made-up world of its server for itself, so each worker has a server of its own.
// As many as a step has processors: with a third, tests ran into their time limit on a busy computer.
const WORKERS = 2;
const at = (worker: number) => `http://localhost:${7799 - worker}`;

export default defineConfig({
  testDir: "tests/browser",
  // Petal lies beside web/, in ../vendor, and has no packages of its own: its parts take React from here.
  tsconfig: "./tsconfig.playwright.json",
  workers: WORKERS,
  timeout: 20_000,
  use: { baseURL: at(Number(process.env.TEST_PARALLEL_INDEX ?? 0)), viewport: { width: 1280, height: 800 } },
  webServer: Array.from({ length: WORKERS }, (_, worker) => ({
    command: "node tests/mock/server.ts",
    env: { PORT: new URL(at(worker)).port },
    url: `${at(worker)}/api/v1/state`,
    reuseExistingServer: false,
  })),
});
