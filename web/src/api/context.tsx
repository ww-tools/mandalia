import { createContext, useContext, useMemo } from 'react';
import type { ReactNode } from 'react';
import { ApiClient } from './client.ts';

const ApiContext = createContext<ApiClient | null>(null);

export function ApiProvider({ client, children }: { client?: ApiClient; children: ReactNode }): React.JSX.Element {
  const value = useMemo(() => client ?? new ApiClient(), [client]);
  return <ApiContext.Provider value={value}>{children}</ApiContext.Provider>;
}

/** The one client every view uses. */
export function useApi(): ApiClient {
  const c = useContext(ApiContext);
  if (c === null) throw new Error('useApi needs an ApiProvider above it');
  return c;
}
