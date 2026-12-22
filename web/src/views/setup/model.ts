// The eleven pages of spec 10 section 1, grouped under the five stations of the drawing, and what each page
// means for the server's ten steps. Pure functions only.
import type { WordKey } from '../../words/index.ts';
import type { StepId, StepRecord, StepStatus, WizardView } from './types.ts';

export const STATIONS = ['place', 'check', 'install', 'connect', 'start'] as const;
export type Station = (typeof STATIONS)[number];

export const PAGE_IDS = ['welcome', 'look', 'folders', 'preflight', 'dependencies', 'instance', 'runtime', 'forge', 'options', 'project', 'finish'] as const;
export type PageId = (typeof PAGE_IDS)[number];

export interface PageDef {
  id: PageId;
  station: Station;
  /** The server steps this page commits. */
  steps: readonly StepId[];
  /** "Skip for now" is offered. */
  optional: boolean;
  /** Runs its steps when the page opens (checks only change nothing). */
  auto: boolean;
  title: WordKey;
}

export const PAGES: readonly PageDef[] = [
  { id: 'welcome', station: 'place', steps: [], optional: false, auto: false, title: 'setup.page.welcome.title' },
  { id: 'look', station: 'place', steps: [], optional: false, auto: false, title: 'look.title' },
  { id: 'folders', station: 'place', steps: ['folders'], optional: false, auto: false, title: 'setup.folders.title' },
  { id: 'preflight', station: 'check', steps: ['preflight'], optional: false, auto: true, title: 'setup.page.preflight.title' },
  { id: 'dependencies', station: 'install', steps: ['dependencies'], optional: false, auto: true, title: 'setup.page.dependencies.title' },
  { id: 'instance', station: 'install', steps: ['instance'], optional: false, auto: false, title: 'setup.page.instance.title' },
  { id: 'runtime', station: 'connect', steps: ['runtime'], optional: true, auto: false, title: 'setup.page.runtime.title' },
  { id: 'forge', station: 'connect', steps: ['forge'], optional: true, auto: false, title: 'setup.page.forge.title' },
  { id: 'options', station: 'start', steps: ['runners', 'look'], optional: false, auto: false, title: 'setup.page.options.title' },
  { id: 'project', station: 'start', steps: ['project'], optional: true, auto: false, title: 'setup.page.project.title' },
  { id: 'finish', station: 'start', steps: ['prove'], optional: false, auto: true, title: 'setup.page.finish.title' },
];

export function pageDef(id: PageId): PageDef {
  return PAGES.find((p) => p.id === id) ?? PAGES[0] ?? fallbackPage;
}

const fallbackPage: PageDef = { id: 'welcome', station: 'place', steps: [], optional: false, auto: false, title: 'setup.page.welcome.title' };

export function isPageId(text: string | undefined): text is PageId {
  return text !== undefined && (PAGE_IDS as readonly string[]).includes(text);
}

export function pageIndex(id: PageId): number {
  return PAGES.findIndex((p) => p.id === id);
}

export function neighbour(id: PageId, by: 1 | -1): PageId {
  const next = PAGES[pageIndex(id) + by];
  return next === undefined ? id : next.id;
}

export function stationIndex(station: Station): number {
  return STATIONS.indexOf(station);
}

export function stepRecord(view: WizardView, id: StepId): StepRecord {
  return view.state.steps.find((s) => s.id === id) ?? { id, status: 'pending', checks: [] };
}

export type PageState = 'pending' | 'done' | 'skipped' | 'failed';

export function pageState(view: WizardView, page: PageDef): PageState {
  if (page.steps.length === 0) return 'pending';
  const statuses: StepStatus[] = page.steps.map((id) => stepRecord(view, id).status);
  if (statuses.includes('failed')) return 'failed';
  if (statuses.every((s) => s === 'skipped')) return 'skipped';
  if (statuses.every((s) => s === 'done' || s === 'skipped')) return 'done';
  return 'pending';
}

/**
 * The page to open at: where setup was left. The server only knows its steps, so a page with none (Welcome, Make it
 * yours) is passed over once anything is done; a server that names the page (`current_page`) is believed.
 */
export function firstOpenPage(view: WizardView): PageId {
  if (isPageId(view.current_page)) return view.current_page;
  if (view.state.steps.every((s) => s.status === 'pending')) return 'welcome';
  const open = PAGES.find((p) => p.steps.length > 0 && p.id !== 'finish' && !['done', 'skipped'].includes(pageState(view, p)));
  return open === undefined ? 'finish' : open.id;
}

/** Whether a step stopped for lack of a restart. */
export function needsRestart(view: WizardView): boolean {
  return view.state.dependency?.state === 'restart_needed' || view.state.resume_pending;
}
