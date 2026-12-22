// A tiny router. Hash-based, so it needs nothing from the server and works the same in the window,
// in a browser and in tests (memory source). Routes come from a registry; see routes.ts.
import { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import type { ComponentType, MouseEvent, ReactNode } from 'react';
import type { WordKey } from '../words/index.ts';

export interface RouteDef {
  /** `/requests/:id`, `/settings/:section`, or `/advanced/*` for a prefix. */
  path: string;
  /** The page's title, as a key of the words table. */
  title: WordKey;
  component: ComponentType;
  /** `app` is inside the top bar and status line (the default); `bare` has neither (setup). */
  frame?: 'app' | 'bare';
  /** Advanced routes are views, not a mode (U8). */
  level?: 'simple' | 'advanced';
}

export type RouteParams = Record<string, string>;

export interface LocationSource {
  get: () => string;
  set: (location: string, replace: boolean) => void;
  subscribe: (listener: () => void) => () => void;
}

export function hashSource(win: Window = window): LocationSource {
  const read = (): string => {
    const h = win.location.hash.replace(/^#/, '');
    return h === '' ? '/' : h;
  };
  return {
    get: read,
    set: (location, replace) => {
      if (replace) win.history.replaceState(null, '', `#${location}`);
      else win.location.hash = location;
      win.dispatchEvent(new HashChangeEvent('hashchange'));
    },
    subscribe: (l) => {
      win.addEventListener('hashchange', l);
      return () => {
        win.removeEventListener('hashchange', l);
      };
    },
  };
}

export function memorySource(initial = '/'): LocationSource {
  let current = initial;
  const listeners = new Set<() => void>();
  return {
    get: () => current,
    set: (location) => {
      current = location;
      listeners.forEach((l) => {
        l();
      });
    },
    subscribe: (l) => {
      listeners.add(l);
      return () => {
        listeners.delete(l);
      };
    },
  };
}

/** Matches a path against a pattern; returns the parameters, or null. */
export function matchPath(pattern: string, path: string): RouteParams | null {
  const p = pattern.split('/').filter(Boolean);
  const a = path.split('/').filter(Boolean);
  const params: RouteParams = {};
  for (let i = 0; i < p.length; i++) {
    const seg = p[i] ?? '';
    if (seg === '*') {
      params['*'] = a.slice(i).map(decodeURIComponent).join('/');
      return params;
    }
    const part = a[i];
    if (part === undefined) return null;
    if (seg.startsWith(':')) params[seg.slice(1)] = decodeURIComponent(part);
    else if (seg !== part) return null;
  }
  return a.length === p.length ? params : null;
}

export function findRoute(routes: readonly RouteDef[], path: string): { route: RouteDef; params: RouteParams } | null {
  // exact patterns first, then prefixes, so `/settings/look` beats `/settings/*`
  const sorted = [...routes].sort((x, y) => Number(x.path.endsWith('*')) - Number(y.path.endsWith('*')));
  for (const route of sorted) {
    const params = matchPath(route.path, path);
    if (params !== null) return { route, params };
  }
  return null;
}

interface RouterValue {
  path: string;
  query: URLSearchParams;
  params: RouteParams;
  route: RouteDef | null;
  navigate: (to: string, options?: { replace?: boolean }) => void;
}

const RouterContext = createContext<RouterValue | null>(null);

export interface RouterProviderProps {
  routes: readonly RouteDef[];
  source?: LocationSource;
  children: ReactNode;
}

export function RouterProvider({ routes, source, children }: RouterProviderProps): React.JSX.Element {
  const src = useMemo(() => source ?? hashSource(), [source]);
  const [location, setLocation] = useState(src.get());
  useEffect(() => {
    setLocation(src.get());
    return src.subscribe(() => {
      setLocation(src.get());
    });
  }, [src]);
  const navigate = useCallback(
    (to: string, options?: { replace?: boolean }) => {
      src.set(to, options?.replace === true);
    },
    [src],
  );
  const value = useMemo<RouterValue>(() => {
    const q = location.indexOf('?');
    const path = q < 0 ? location : location.slice(0, q);
    const query = new URLSearchParams(q < 0 ? '' : location.slice(q + 1));
    const found = findRoute(routes, path);
    return { path, query, params: found?.params ?? {}, route: found?.route ?? null, navigate };
  }, [location, routes, navigate]);
  return <RouterContext.Provider value={value}>{children}</RouterContext.Provider>;
}

function useRouter(): RouterValue {
  const v = useContext(RouterContext);
  if (v === null) throw new Error('the router is missing: wrap the page in RouterProvider');
  return v;
}

/** The current route: its path, query string, parameters and definition. */
export function useRoute(): Omit<RouterValue, 'navigate'> {
  const { path, route, params, query } = useRouter();
  return { path, route, params, query };
}
export function useNavigate(): RouterValue['navigate'] {
  return useRouter().navigate;
}
export function useParams(): RouteParams {
  return useRouter().params;
}
export function useQuery(): URLSearchParams {
  return useRouter().query;
}

export interface LinkProps {
  to: string;
  children: ReactNode;
  className?: string;
  'aria-label'?: string;
}

/** A real link (an `<a>`), so it can be opened, copied and reached by keyboard. */
export function Link({ to, children, className, 'aria-label': ariaLabel }: LinkProps): React.JSX.Element {
  const { navigate } = useRouter();
  const onClick = (e: MouseEvent<HTMLAnchorElement>): void => {
    if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    navigate(to);
  };
  return (
    <a href={`#${to}`} className={className} aria-label={ariaLabel} onClick={onClick}>
      {children}
    </a>
  );
}
