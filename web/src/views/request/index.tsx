// The request view: a request's page and the Needs you page. Exports `routes`; the frame imports it.
import type { RouteDef } from '../../app/router.tsx';
import { NeedsYouPage } from './NeedsYouPage.tsx';
import { RequestPage } from './RequestPage.tsx';

export const routes: readonly RouteDef[] = [
  { path: '/requests/:id', title: 'request.title', component: RequestPage },
  { path: '/needs-you', title: 'request.needs.page_title', component: NeedsYouPage },
];
