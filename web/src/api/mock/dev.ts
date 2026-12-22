// `vite dev` and the mock-served static bundle: when the page is opened with `?mock=<scenario>` (or in dev with
// no real kernel), the mock kernel answers. In a production build served by a real kernel nothing happens.
import type { MockKernel } from './kernel.ts';
import { isScenario } from './scenarios.ts';
import type { ScenarioName } from './scenarios.ts';

declare global {
  interface Window {
    /** The running mock, for poking at from the browser console in dev. */
    __mock?: MockKernel;
  }
}

export async function installMockForDev(): Promise<void> {
  if (!import.meta.env.DEV) return;
  const asked = new URLSearchParams(window.location.search).get('mock') ?? 'default';
  const scenario: ScenarioName = isScenario(asked) ? asked : 'default';
  const { installMock } = await import('./install.ts');
  const { kernel } = installMock({ scenario });
  window.__mock = kernel;
}
