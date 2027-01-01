import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  // Petal brings style sheets, which only Vite can read: its parts are built with the tests.
  test: { include: ["src/**/*.test.{ts,tsx}"], passWithNoTests: true, server: { deps: { inline: ["petal"] } } },
});
