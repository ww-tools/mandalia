// Puts a mock kernel where the client looks for `fetch`. Returns a function that puts the real one back.
import { createMockKernel } from './kernel.ts';
import type { MockKernel, MockKernelOptions } from './kernel.ts';

export function installMock(options: MockKernelOptions = {}): { kernel: MockKernel; uninstall: () => void } {
  const kernel = createMockKernel(options);
  const original = globalThis.fetch;
  globalThis.fetch = kernel.fetch;
  return {
    kernel,
    uninstall: () => {
      globalThis.fetch = original;
    },
  };
}
