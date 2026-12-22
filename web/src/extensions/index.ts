// Extension slots (spec 05 section 2): the loader, the slot component, the host context and the module page.
// `routes` is the one page a module's `nav` entry opens.
import type { RouteDef } from '../app/router.tsx';
import type { ModuleUiSlot } from '../api/types.ts';
import { ModulePage } from './ModulePage.tsx';

export { ExtensionProvider, useContributions, useExtensions } from './ExtensionProvider.tsx';
export { ExtensionError, ExtensionSlot } from './ExtensionSlot.tsx';
export { createHostContext } from './host.ts';
export { ModuleLoader, entryUrl } from './loader.ts';
export type { HostContext, MandaliaEvent } from './host-context.ts';

export const slots: readonly ModuleUiSlot[] = ['nav', 'dashboard.widget', 'ticket.panel', 'project.panel', 'run.panel', 'settings.section'];

export const routes: readonly RouteDef[] = [{ path: '/modules/:id', title: 'extensions.nav_label', component: ModulePage }];
