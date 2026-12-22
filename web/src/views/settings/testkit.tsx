// Test helper: the whole frame at a Settings path, against a mock kernel that the test may change before the page
// is drawn (the page reads the kernel as soon as it is rendered).
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from '../../app/App.tsx';
import { memorySource } from '../../app/router.tsx';
import { ApiClient } from '../../api/client.ts';
import { createMockKernel } from '../../api/mock/kernel.ts';
import type { MockKernel, MockKernelOptions } from '../../api/mock/kernel.ts';
import { routes } from './index.tsx';

export function renderSettings(at: string, options: MockKernelOptions & { prepare?: (kernel: MockKernel) => void } = {}) {
  const { prepare, ...kernelOptions } = options;
  const kernel = createMockKernel(kernelOptions);
  prepare?.(kernel);
  let n = 0;
  const client = new ApiClient({ fetch: kernel.fetch, newKey: () => `key-${++n}` });
  const result = render(<App client={client} source={memorySource(at)} stream={false} routes={routes} />);
  return { ...result, kernel, client, user: userEvent.setup() };
}

/** Settings at one address, once a section is drawn. */
export async function openSettings(at: string, options: Parameters<typeof renderSettings>[1] = {}) {
  const h = renderSettings(at, options);
  await screen.findByRole('heading', { level: 2, name: /./ });
  return h;
}
