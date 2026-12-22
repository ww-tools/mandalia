// The settings view: every section of spec 11-app section 5, generated from the one schema. Export `routes`.
import './settings.css';
import type { RouteDef } from '../../app/router.tsx';
import { SettingsPage } from './SettingsPage.tsx';

// `/settings/advanced` is its own route so that it is an Advanced view (U8); the same page draws it.
export const routes: readonly RouteDef[] = [
  { path: '/settings', title: 'settings.title', component: SettingsPage },
  { path: '/settings/advanced', title: 'settings.section.advanced', component: SettingsPage, level: 'advanced' },
  { path: '/settings/:section', title: 'settings.title', component: SettingsPage },
];
