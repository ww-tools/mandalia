import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "tests/browser",
  workers: 1,
  timeout: 20_000,
  use: { baseURL: "http://localhost:7799", viewport: { width: 1280, height: 800 } },
  webServer: { command: "node tests/mock/server.ts", url: "http://localhost:7799/api/v1/state", reuseExistingServer: false },
});
