// Test helpers: render a view or the whole app against the mock kernel, with a memory router.
import { render } from '@testing-library/react';
import type { RenderResult } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { UserEvent } from '@testing-library/user-event';
import type { ReactElement } from 'react';
import type { Importer } from '../extensions/loader.ts';
import { App } from '../app/App.tsx';
import { memorySource } from '../app/router.tsx';
import type { RouteDef } from '../app/router.tsx';
import type { ModuleInfo } from '../api/types.ts';
import { ApiClient } from '../api/client.ts';
import { ApiProvider } from '../api/context.tsx';
import { createMockKernel } from '../api/mock/kernel.ts';
import type { MockKernel, MockKernelOptions } from '../api/mock/kernel.ts';
import { PreferencesProvider } from '../theme/preferences.tsx';

export interface Harness extends RenderResult {
  kernel: MockKernel;
  client: ApiClient;
  user: UserEvent;
}

/** The whole app, with its address. */
export interface AppHarness extends Harness {
  at: () => string;
  /** Changes the address, as the browser's own bar does. */
  go: (to: string) => void;
}

/** A client that talks to a fresh mock kernel, with a fixed idempotency key counter. */
export function mockClient(options: MockKernelOptions = {}): { kernel: MockKernel; client: ApiClient } {
  const kernel = createMockKernel(options);
  let n = 0;
  const client = new ApiClient({ fetch: kernel.fetch, newKey: () => `key-${++n}` });
  return { kernel, client };
}

/** Renders one element (a primitive or a view's component) with the providers a view needs, but no frame. */
export function renderWithApi(ui: ReactElement, options: MockKernelOptions = {}): Harness {
  const { kernel, client } = mockClient(options);
  const result = render(
    <ApiProvider client={client}>
      <PreferencesProvider>{ui}</PreferencesProvider>
    </ApiProvider>,
  );
  return { ...result, kernel, client, user: userEvent.setup() };
}

export interface RenderAppOptions extends MockKernelOptions {
  at?: string;
  routes?: readonly RouteDef[];
  stream?: boolean;
  importer?: Importer;
  /** Modules the kernel lists (the mock has one that is off). */
  modules?: ModuleInfo[];
}

/** Renders the whole frame at a path. Pass `routes` to test one view's routes alone. */
export function renderApp(options: RenderAppOptions = {}): AppHarness {
  const { kernel, client } = mockClient(options);
  if (options.modules !== undefined) kernel.state.modules = options.modules;
  const source = memorySource(options.at ?? '/');
  const result = render(<App client={client} source={source} stream={options.stream ?? false} {...(options.importer === undefined ? {} : { importer: options.importer })} {...(options.routes === undefined ? {} : { routes: options.routes })} />);
  return { ...result, kernel, client, user: userEvent.setup(), at: source.get, go: (to) => { source.set(to, false); } };
}
