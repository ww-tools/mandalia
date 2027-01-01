import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  build: { outDir: "dist", assetsInlineLimit: 0 },
  // Petal brings style sheets, which only Vite can read: its parts are built with the tests.
  test: { environment: "jsdom", include: ["tests/unit/**/*.test.{ts,tsx}"], server: { deps: { inline: ["petal"] } } },
});
