// The client of the setup server and the timing of its polling, passed down so a test can swap in a mock server.
import { createContext, useContext, useMemo } from 'react';
import type { ReactNode } from 'react';
import { createWizardClient } from './client.ts';
import type { WizardApi } from './client.ts';

export interface WizardEnv {
  client: WizardApi;
  /** How long to wait between looks at a running step, in milliseconds. */
  pollMs: number;
}

const Context = createContext<WizardEnv | null>(null);

export function WizardProvider({ client, pollMs = 700, children }: { client?: WizardApi; pollMs?: number; children: ReactNode }): React.JSX.Element {
  const value = useMemo<WizardEnv>(() => ({ client: client ?? createWizardClient(), pollMs }), [client, pollMs]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

let fallback: WizardEnv | null = null;

/** The provider's client, or a client of this page's own server when no provider is above. */
export function useWizardEnv(): WizardEnv {
  const c = useContext(Context);
  if (c !== null) return c;
  fallback ??= { client: createWizardClient(), pollMs: 700 };
  return fallback;
}
