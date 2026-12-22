// Extension slots (spec 05 section 2): the loader, the slot component, the host context and the module page are
// in the files beside this one.
// `routes` is the one page a module's `nav` entry opens.
import type { RouteDef } from '../app/router.tsx';
import { ModulePage } from './ModulePage.tsx';

export const routes: readonly RouteDef[] = [{ path: '/modules/:id', title: 'extensions.nav_label', component: ModulePage }];
