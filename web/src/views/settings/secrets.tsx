// The credentials the kernel holds (write-only). One read for the whole page; a control reloads it after a change.
import { createContext, useContext } from 'react';
import type { ReactNode } from 'react';
import { useResource } from '../../api/hooks.ts';
import type { Resource } from '../../api/hooks.ts';
import type { SecretInfo } from '../../api/types.ts';

interface SecretsValue {
  secrets: Resource<SecretInfo[]>;
  reload: () => void;
}

const SecretsContext = createContext<SecretsValue | null>(null);

export function SecretsProvider({ children }: { children: ReactNode }): React.JSX.Element {
  const { resource, reload } = useResource(async (c, signal) => (await c.call('GET /secrets', { query: { limit: 500 }, signal })).items, [], { refreshOn: ['secret.'] });
  return <SecretsContext.Provider value={{ secrets: resource, reload }}>{children}</SecretsContext.Provider>;
}

export function useSecrets(): SecretsValue {
  const v = useContext(SecretsContext);
  if (v === null) throw new Error('useSecrets needs a SecretsProvider above it');
  return v;
}
