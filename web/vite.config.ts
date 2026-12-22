import { resolve } from 'node:path';
import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

export default defineConfig({
  plugins: [react()],
  build: {
    outDir: 'dist',
    sourcemap: false,
    target: 'es2022',
    rolldownOptions: { input: { index: resolve(import.meta.dirname, 'index.html'), 'mark-test': resolve(import.meta.dirname, 'mark-test.html') } },
  },
  server: { host: '0.0.0.0', port: 5173 },
  test: {
    environment: 'jsdom',
    setupFiles: ['./src/test/setup.ts'],
    include: ['src/**/*.test.{ts,tsx}', 'scripts/**/*.test.mjs'],
    css: false,
    restoreMocks: true,
    testTimeout: 15000,
    // One worker for each processor core does not fit in the memory of a small machine, or
    // beside another build: the pages then run into the time limit above.
    maxWorkers: 6,
  },
});
