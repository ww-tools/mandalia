// Test helper for the Advanced views: like `renderApp`, but the kernel's state can be set before the page reads it.
import { render } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App } from '../../app/App.tsx';
import { memorySource } from '../../app/router.tsx';
import { clearAdvanced, seedRich } from '../../api/mock/handlers/advanced.ts';
import type { MockKernel } from '../../api/mock/kernel.ts';
import type { ScenarioName } from '../../api/mock/scenarios.ts';
import { mockClient } from '../../test/render.tsx';
import type { Harness } from '../../test/render.tsx';
import { routes } from './index.tsx';

export interface AdvancedOptions {
  scenario?: ScenarioName;
  /** `rich` (the default): the fuller seed of this view (several services, schedules, problems, workers, a run at an approval step). `none` (the default for the empty scenario): all of them empty. `shared`: as the shared seed has them. */
  data?: 'shared' | 'rich' | 'none';
  /** Change the kernel's state before the page reads it. */
  prepare?: (kernel: MockKernel) => void;
}

export function renderAdvanced(at: string, options: AdvancedOptions = {}): Harness {
  const { kernel, client } = mockClient(options.scenario === undefined ? {} : { scenario: options.scenario });
  const data = options.data ?? (options.scenario === 'empty' ? 'none' : 'rich');
  if (data === 'rich') seedRich(kernel);
  if (data === 'none') clearAdvanced(kernel);
  options.prepare?.(kernel);
  const result = render(<App client={client} source={memorySource(at)} stream={false} routes={routes} />);
  return { ...result, kernel, client, user: userEvent.setup() };
}
