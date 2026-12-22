// The one list of mock handler groups. Each view agent edits its own group file (it already exists, with the first
// version of that view's endpoints) and never this list. To split a group over more files, import them from your
// own group file.
import { advanced } from './advanced.ts';
import { core } from './core.ts';
import { home } from './home.ts';
import { projects } from './projects.ts';
import { request } from './request.ts';
import { settings } from './settings.ts';
import { setup } from './setup.ts';
import type { HandlerGroup } from './types.ts';

export const handlerGroups: readonly HandlerGroup[] = [core, home, request, projects, settings, advanced, setup];
