import { screen } from '@testing-library/react';
// Renders the Setup view against the mock of the setup server, with a memory router. Tests only.
import { render } from '@testing-library/react';
import type { RenderResult } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { UserEvent } from '@testing-library/user-event';
import { ApiProvider } from '../../api/context.tsx';
import { memorySource, RouterProvider, useRoute } from '../../app/router.tsx';
import type { LocationSource } from '../../app/router.tsx';
import { PreferencesProvider } from '../../theme/preferences.tsx';
import { mockClient } from '../../test/render.tsx';
import { WizardProvider } from './context.tsx';
import { routes } from './index.tsx';
import { createMockWizard } from './mock-server.ts';
import type { MockWizard, MockWizardOptions } from './mock-server.ts';

function Outlet(): React.JSX.Element | null {
  const { route } = useRoute();
  const Component = route?.component;
  return Component === undefined ? null : <Component />;
}

interface SetupHarness extends RenderResult {
  wizard: MockWizard;
  user: UserEvent;
  source: LocationSource;
}

interface RenderSetupOptions extends MockWizardOptions {
  at?: string;
  /** Reuse a server from an earlier render: the window was closed and opened again. */
  wizard?: MockWizard;
}

export function renderSetup(options: RenderSetupOptions = {}): SetupHarness {
  const wizard = options.wizard ?? createMockWizard(options);
  const source = memorySource(options.at ?? '/setup');
  // No data root exists yet during setup, so the kernel has no personal choices to give: the page keeps its own.
  const { client, kernel } = mockClient();
  kernel.failEvery(/\/personal$/, 404, 'not_found', 'There is no data folder yet.');
  const result = render(
    <ApiProvider client={client}>
      <PreferencesProvider>
        <WizardProvider client={wizard.client} pollMs={1}>
          <RouterProvider routes={routes} source={source}>
            <Outlet />
          </RouterProvider>
        </WizardProvider>
      </PreferencesProvider>
    </ApiProvider>,
  );
  return { ...result, wizard, source, user: userEvent.setup() };
}

/** The page's heading, once the page is there. */
export const h1 = (name: string | RegExp): Promise<HTMLElement> => screen.findByRole('heading', { level: 1, name });
