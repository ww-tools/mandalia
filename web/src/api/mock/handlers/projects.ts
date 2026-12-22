// Projects, the folder chooser, and the project-setup (onboard) role. Owned by the projects view.
import type { FolderEntry, FolderListing, Project, ProjectSource, TicketSummary } from '../../types.ts';
import type { MockKernel } from '../kernel.ts';
import { onboardFor, withGates } from '../planner.ts';
import { nextId } from '../state.ts';
import { refreshProjectCounts } from './home.ts';
import { fail, paginate, route } from './types.ts';
import type { HandlerGroup, Route } from './types.ts';

const SEP = '\\';
const HOME = `C:${SEP}Users${SEP}you`;

/** The pretend disk. Names only: the folder list never shows files (spec 10 section 1). */
const TREE: Record<string, string[]> = {
  [HOME]: ['code', 'Desktop', 'Documents', 'mandalia'],
  [`${HOME}${SEP}code`]: ['blog', 'my-site', 'old-project', 'empty-notes', 'broken-site'],
  [`${HOME}${SEP}mandalia`]: ['shop-api', 'docs'],
  [`${HOME}${SEP}Documents`]: ['taxes', 'photos'],
  [`${HOME}${SEP}Desktop`]: [],
  'D:\\': ['Sites', 'Backups'],
  'D:\\Sites': ['My Site'],
};
const ROOTS: FolderEntry[] = [
  { name: 'Your folder', path: HOME },
  { name: 'Drive C', path: 'C:\\' },
  { name: 'Drive D', path: 'D:\\' },
];

function entries(path: string): FolderEntry[] | null {
  const names = TREE[path];
  if (names !== undefined) return names.map((n) => ({ name: n, path: `${path.replace(/\\$/, '')}${SEP}${n}` }));
  // anything below a known folder that is not listed is empty but exists when its parent lists it
  const cut = path.lastIndexOf(SEP);
  const parent = cut > 2 ? path.slice(0, cut) : path.slice(0, 3);
  const siblings = TREE[parent];
  if (siblings?.includes(path.slice(cut + 1)) === true) return [];
  return null;
}

function folderExists(path: string): boolean {
  return entries(path) !== null || path === 'C:\\';
}

function sourceFolder(source: ProjectSource, home: string, name: string): string {
  if (source.kind === 'folder') return source.path;
  return `${home}${SEP}${name}`;
}

function nameFor(source: ProjectSource): string {
  switch (source.kind) {
    case 'folder':
      return source.path.split(/[\\/]/).filter(Boolean).pop() ?? 'project';
    case 'address':
      return (source.url.split('/').filter(Boolean).pop() ?? 'project').replace(/\.git$/, '');
    case 'starter':
      return `my-${source.starter}`;
    case 'host_repo':
      return source.repo.split('/').pop() ?? 'project';
  }
}

function fileRequest(k: MockKernel, p: Project, title: string): TicketSummary {
  const id = nextId(k.state, p.key, 40);
  return { id, project: p.id, project_name: p.name, kind: 'change', title, stage: 'asked', column: 'asked', effort: 'small', who: null, since: k.state.now.toISOString(), note: null, waiting_on_you: null, published_at: null };
}

const hostRepos: Route = route('GET /code-host/repos', (_req, k) => {
  const forge = k.state.setup.steps.find((s) => s.id === 'forge');
  if (forge?.status.state !== 'done') return fail(409, 'conflict', 'No code host is connected.');
  const repos = k.state.ext.get('projects:repos');
  const items = Array.isArray(repos) ? (repos as { name: string; description: string | null }[]) : [{ name: 'you/blog', description: 'My blog' }, { name: 'you/recipes', description: null }];
  return { items, next: null };
});

export const projects: HandlerGroup = [
  route('GET /projects', (r, k) => paginate(k.state.projects, r.query)),
  route('GET /projects/{id}', (r, k) => k.state.projects.find((p) => p.id === r.params['id']) ?? fail(404, 'not_found', 'There is no such project.')),
  route('POST /projects', (r, k) => {
    const src = r.body.source;
    if (src.kind === 'folder') {
      if (/^[a-z]:\\(windows|program files)/i.test(src.path) || src.path.startsWith('\\\\')) return fail(422, 'folder_not_allowed', 'That folder is owned by the system or is on a network.');
      if (!folderExists(src.path)) return fail(404, 'folder_missing', 'That folder does not exist.');
      if (k.state.projects.some((p) => p.folder === src.path)) return fail(409, 'project_exists', 'That folder is already a project.');
    }
    if (src.kind === 'address' && /unreachable|nowhere/i.test(src.url)) return fail(502, 'address_unreachable', 'That address did not answer.');
    const name = r.body.name ?? nameFor(src);
    if (k.state.projects.some((p) => p.id === name)) return fail(409, 'project_exists', 'A project with that name is already added.');
    const home = String(k.state.config.values['projects.home'] ?? `${HOME}${SEP}mandalia`);
    const p: Project = {
      id: name,
      name,
      key: name.replace(/[^a-z]/gi, '').slice(0, 4).toUpperCase().padEnd(2, 'X'),
      source: src,
      folder: sourceFolder(src, home, name),
      existing_folder: src.kind === 'folder',
      default_branch: 'main',
      onboarding: 'none',
      has_checks: false,
      warnings: [],
      counts: { requests_open: 0, needs_you: 0 },
    };
    k.state.projects.push(p);
    k.audit('project.added', p.id, `Project ${p.name} was added.`);
    return p;
  }),
  route('DELETE /projects/{id}', (r, k) => {
    const i = k.state.projects.findIndex((p) => p.id === r.params['id']);
    if (i < 0) return fail(404, 'not_found', 'There is no such project.');
    // Unfinished work is not thrown away: the person ends it first. The history stays.
    const open = k.state.tickets.filter((t) => t.project === r.params['id'] && t.stage !== 'published' && t.stage !== 'cancelled').length;
    if (open > 0) return fail(409, 'conflict', `${open === 1 ? '1 request is' : `${open} requests are`} not finished. Cancel or finish ${open === 1 ? 'it' : 'them'} first, then stop using the project. Nothing was changed.`);
    k.state.projects.splice(i, 1);
    k.audit('project.removed', r.params['id'] ?? '', 'A project was removed. Its folder was left alone.');
    return { removed: r.params['id'] ?? '' };
  }),
  route('GET /folders', (r) => {
    const path = r.query.get('path') ?? '';
    if (path === '') return { path: '', parent: null, roots: ROOTS, folders: ROOTS } satisfies FolderListing;
    const list = entries(path);
    if (list === null && path !== 'C:\\') return fail(404, 'folder_missing', 'That folder does not exist.');
    const cut = path.lastIndexOf(SEP);
    const parent = path.length <= 3 ? '' : cut <= 2 ? path.slice(0, 3) : path.slice(0, cut);
    return { path, parent, roots: ROOTS, folders: list ?? [{ name: 'Users', path: 'C:\\Users' }] } satisfies FolderListing;
  }),
  route('POST /projects/{id}/onboard', (r, k) => {
    const p = k.state.projects.find((x) => x.id === r.params['id']);
    if (p === undefined) return fail(404, 'not_found', 'There is no such project.');
    if (k.state.ext.get('scenario:onboardFails') === true) return fail(422, 'onboard_failed', 'The project could not be read.');
    // the "reading" scenario: the first answer says it is still reading; the next read finds the proposal
    if (k.state.ext.get('scenario:onboardReading') === true) {
      const reading = { state: 'reading' as const, project: p.id };
      k.state.onboard.set(p.id, reading);
      return reading;
    }
    const proposal = onboardFor(p, k.state.ext.get('scenario:onboardNoImage') === true);
    k.state.onboard.set(p.id, proposal);
    p.onboarding = 'proposed';
    return proposal;
  }),
  route('GET /projects/{id}/onboard', (r, k) => {
    const id = r.params['id'] ?? '';
    const p = k.state.projects.find((x) => x.id === id);
    const found = k.state.onboard.get(id);
    if (p !== undefined && found?.state === 'reading') {
      const proposal = onboardFor(p);
      k.state.onboard.set(id, proposal);
      p.onboarding = 'proposed';
      return proposal;
    }
    return found ?? fail(404, 'not_found', 'Nothing has been proposed for this project.');
  }),
  route('POST /projects/{id}/onboard/accept', (r, k) => {
    const p = k.state.projects.find((x) => x.id === r.params['id']);
    const proposal = k.state.onboard.get(r.params['id'] ?? '');
    if (p === undefined || proposal === undefined || proposal.state !== 'ready') return fail(409, 'conflict', 'There is no proposal waiting to be used.');
    // A proposal that was used is gone.
    k.state.onboard.delete(p.id);
    p.onboarding = 'accepted';
    p.has_checks = !proposal.nothing_checks;
    k.state.manifests.set(p.id, { text: proposal.manifest, version: 1 });
    const id = nextId(k.state, p.key, 40);
    const t = { id, project: p.id, project_name: p.name, kind: 'change' as const, title: `Set up ${p.name}`, stage: 'asked' as const, column: 'asked' as const, effort: 'small' as const, who: null, since: k.state.now.toISOString(), note: null, waiting_on_you: null, published_at: null };
    k.state.tickets.unshift({ ...t, body: 'Saves how this project is checked.', plain_summary: null, stage_sentence: 'Waiting for a worker to pick it up.', timeline: [], attempts: [], cost: { amount: 0, currency: 'USD' }, merged_commit: null, criteria: [], try_it: null, undo: { available: false, reason: 'It is not published yet.' }, needs_you: [], deps: [], run: null });
    refreshProjectCounts(k);
    return t;
  }),
  route('GET /projects/{id}/manifest', (r, k) => {
    const id = r.params['id'] ?? '';
    const p = k.state.projects.find((x) => x.id === id);
    if (p === undefined) return fail(404, 'not_found', 'There is no such project.');
    let m = k.state.manifests.get(id);
    if (m === undefined && p.onboarding === 'accepted') {
      // an accepted project from the seed: give it a saved setup of its own, once
      const checks = p.has_checks ? [{ id: 'tests', run: 'npm test' }, { id: 'lint', run: 'npm run lint' }] : [];
      m = { text: withGates(`schema = 1\nkey = "${p.key}"\ndefault_branch = "${p.default_branch}"\n`, checks), version: 1 };
      k.state.manifests.set(id, m);
    }
    // With nothing saved yet the text is empty.
    return { project: id, ...(m ?? { text: '', version: 0 }) };
  }),
  route('POST /projects/{id}/manifest', (r, k) => {
    const p = k.state.projects.find((x) => x.id === r.params['id']);
    if (p === undefined) return fail(404, 'not_found', 'There is no such project.');
    const m = k.state.manifests.get(p.id);
    if ((m?.version ?? 0) !== r.body.version) return fail(409, 'config_changed', 'This was changed in the meantime. Load it again.');
    if (!r.body.text.includes(`key = "${p.key}"`)) return fail(422, 'validation_failed', 'Some values are not right.', [{ key: 'key', message: 'The key must stay the same.' }]);
    k.state.manifests.set(p.id, { text: r.body.text, version: (m?.version ?? 0) + 1 });
    if (p.onboarding === 'proposed') {
      k.state.onboard.delete(p.id);
      p.onboarding = 'accepted';
      p.has_checks = r.body.text.includes('[[gate]]');
    }
    return fileRequest(k, p, `Change how ${p.name} is checked`);
  }),
  hostRepos,
];
