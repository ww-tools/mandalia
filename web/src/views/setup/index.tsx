// The setup view group: the first run of mandalia, and the pages it is reached by again from Settings.
// One route with the page in it (`/setup/folders`); `/setup` opens where setup was left.
import type { RouteDef } from '../../app/router.tsx';
import { SetupView } from './SetupView.tsx';

export { WizardProvider } from './context.tsx';
export { createWizardClient } from './client.ts';
export type { WizardApi } from './client.ts';

export const routes: readonly RouteDef[] = [
  { path: '/setup', title: 'setup.title', component: SetupView, frame: 'bare' },
  { path: '/setup/:station', title: 'setup.title', component: SetupView, frame: 'bare' },
];
