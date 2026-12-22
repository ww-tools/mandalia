// The home view: Your requests, Needs you and Activity. See HomePage.tsx.
import type { RouteDef } from '../../app/router.tsx';
import { HomePage } from './HomePage.tsx';

export const routes: readonly RouteDef[] = [{ path: '/', title: 'home.board.title', component: HomePage }];
