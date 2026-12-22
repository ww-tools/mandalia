// The projects views: the list, Add a project, and a project's page with its Settings (spec 11-app 4.2 and 5).
import type { RouteDef } from '../../app/router.tsx';
import { AddProject } from './AddProject.tsx';
import { ProjectList } from './ProjectList.tsx';
import { ProjectPage } from './ProjectPage.tsx';
import './projects.css';

export const routes: readonly RouteDef[] = [
  { path: '/projects', title: 'projects.title', component: ProjectList },
  { path: '/projects/add', title: 'projects.add', component: AddProject },
  { path: '/projects/:id', title: 'projects.title', component: ProjectPage },
];
