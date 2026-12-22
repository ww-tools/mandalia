// The route registry. Each view folder exports `routes`; the frame lists all of them here. A view agent
// changes only its own folder, so this file is written once and not touched again.
import { routes as extensions } from '../extensions/index.ts';
import { routes as advanced } from '../views/advanced/index.tsx';
import { routes as home } from '../views/home/index.tsx';
import { routes as projects } from '../views/projects/index.tsx';
import { routes as request } from '../views/request/index.tsx';
import { routes as settings } from '../views/settings/index.tsx';
import { routes as setup } from '../views/setup/index.tsx';
import type { RouteDef } from './router.tsx';

export const allRoutes: readonly RouteDef[] = [...home, ...request, ...projects, ...settings, ...advanced, ...setup, ...extensions];
