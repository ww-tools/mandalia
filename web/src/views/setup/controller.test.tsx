// enforces: spec 10 section 2: the page shows the latest view the setup program gave, whatever order answers arrive in.
import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { memorySource, RouterProvider } from '../../app/router.tsx';
import type { WizardApi } from './client.ts';
import { useSetup } from './controller.ts';
import { createMockWizard } from './mock-server.ts';
import { createWizardClient } from './client.ts';

describe('Reading the setup program', () => {
  it('never puts an older answer over a newer one', async () => {
    const real = createWizardClient(createMockWizard().fetch);
    const view = await real.state();
    const answers: ((changes: string) => void)[] = [];
    const client: WizardApi = {
      ...real,
      state: () => new Promise((resolve) => answers.push((changes) => resolve({ ...view, changes: [changes] }))),
    };
    const source = memorySource('/setup/runtime');
    const hook = renderHook(() => useSetup(client, 10, 'runtime', () => undefined), {
      wrapper: ({ children }) => (
        <RouterProvider routes={[]} source={source}>
          {children}
        </RouterProvider>
      ),
    });
    await act(() => Promise.resolve(answers[0]?.('first')));
    await waitFor(() => expect(hook.result.current.controller).not.toBeNull());
    act(() => hook.result.current.controller?.reload());
    act(() => hook.result.current.controller?.reload());
    await act(() => Promise.resolve(answers[2]?.('newer')));
    await act(() => Promise.resolve(answers[1]?.('older')));
    expect(hook.result.current.controller?.view.changes).toEqual(['newer']);
  });
});
