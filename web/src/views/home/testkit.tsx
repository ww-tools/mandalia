// Helpers for the Home tests: render the view's own route inside the frame, and put one mock endpoint first.
import { handlerGroups } from '../../api/mock/handlers/registry.ts';
import { fail, route } from '../../api/mock/handlers/types.ts';
import type { HandlerGroup } from '../../api/mock/handlers/types.ts';
import type { Page } from '../../api/types.ts';
import { useParams } from '../../app/router.tsx';
import type { RouteDef } from '../../app/router.tsx';
import { renderApp } from '../../test/render.tsx';
import type { Harness, RenderAppOptions } from '../../test/render.tsx';
import { routes as homeRoutes } from './index.tsx';

export { fail, route };

function Elsewhere({ path }: { path: string }): React.JSX.Element {
  return <p data-testid="elsewhere">{path}</p>;
}

function RequestStand(): React.JSX.Element {
  const { id } = useParams();
  return <Elsewhere path={`/requests/${id ?? ''}`} />;
}

/** The Home route plus plain stand-ins for the pages its buttons go to. */
export const routes: readonly RouteDef[] = [
  ...homeRoutes,
  {
    path: '/projects/add',
    title: 'projects.add',
    component: () => <Elsewhere path="/projects/add" />,
  },
  {
    path: '/requests/:id',
    title: 'request.title',
    component: RequestStand,
  },
];

export function renderHome(options: RenderAppOptions = {}): Harness {
  return renderApp({ at: '/', routes, ...options });
}

/** Handlers that come before the usual ones, so they answer first. */
export function renderHomeWith(group: HandlerGroup, options: RenderAppOptions = {}): Harness {
  return renderHome({ groups: [group, ...handlerGroups], ...options });
}

export function empty<T>(): Page<T> {
  return { items: [], next: null };
}
