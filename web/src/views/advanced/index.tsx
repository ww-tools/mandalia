// The Advanced views (spec 03 section 10; U8: one click away, never required). The engine's own words are allowed
// here, and only here. Routes: /advanced and one path for each view; tickets and runs have a page for one item.
import './advanced.css';
import type { RouteDef } from '../../app/router.tsx';
import { BudgetView } from './Budget.tsx';
import { Overview } from './Overview.tsx';
import { RunDetailView, RunList } from './Runs.tsx';
import { ScheduleList } from './Schedules.tsx';
import { ServiceList } from './Services.tsx';
import { SystemView } from './System.tsx';
import { TicketDetailView, TicketList } from './Tickets.tsx';

export const routes: readonly RouteDef[] = [
  { path: '/advanced', title: 'advanced.title', component: Overview, level: 'advanced' },
  { path: '/advanced/tickets', title: 'advanced.tickets', component: TicketList, level: 'advanced' },
  { path: '/advanced/tickets/:id', title: 'advanced.ticket', component: TicketDetailView, level: 'advanced' },
  { path: '/advanced/runs', title: 'advanced.runs', component: RunList, level: 'advanced' },
  { path: '/advanced/runs/:id', title: 'advanced.run', component: RunDetailView, level: 'advanced' },
  { path: '/advanced/services', title: 'advanced.services', component: ServiceList, level: 'advanced' },
  { path: '/advanced/schedules', title: 'advanced.schedules', component: ScheduleList, level: 'advanced' },
  { path: '/advanced/budget', title: 'advanced.budget', component: BudgetView, level: 'advanced' },
  { path: '/advanced/system', title: 'advanced.system', component: SystemView, level: 'advanced' },
  { path: '/advanced/*', title: 'advanced.title', component: Overview, level: 'advanced' },
];
