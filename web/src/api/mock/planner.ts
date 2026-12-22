// The planner (`intake`) and project-setup (`onboard`) roles, played from fixtures: a clear request, a vague
// one that answers with a question, an oversized one that becomes several requests in order, and a duplicate.
import type { Draft, DraftRequest, Effort, OnboardCheck, OnboardProposal, Project } from '../types.ts';
import type { MockState } from './state.ts';
import { iso, nextId } from './state.ts';

const STOP = new Set(['a', 'an', 'the', 'to', 'for', 'of', 'in', 'on', 'and', 'add', 'make', 'my', 'please']);

function words(text: string): string[] {
  return text
    .toLowerCase()
    .replace(/[^a-z0-9\s]/g, ' ')
    .split(/\s+/)
    .filter((w) => w !== '' && !STOP.has(w));
}

function sentenceCase(text: string): string {
  const t = text.trim().replace(/[.!]+$/, '');
  return t.charAt(0).toUpperCase() + t.slice(1);
}

function titleOf(text: string): string {
  const t = sentenceCase(text);
  const cut = t.split(/\s+/).slice(0, 8).join(' ');
  return cut;
}

function oneRequest(order: number, text: string, effort: Effort): DraftRequest {
  const title = titleOf(text);
  return {
    order,
    title,
    summary: `${title}. Nothing else in the project will change.`,
    done_when: [
      { sentence: 'It does what you asked.', detail: { kind: 'judgement', text: 'The Reviewer reads the change against your words.' } },
      { sentence: 'All the project\'s tests still pass.', detail: { kind: 'command', text: 'npm test' } },
    ],
    effort,
  };
}

export function isVague(text: string): boolean {
  const w = text.trim().split(/\s+/);
  return w.length < 4 || (/\b(better|nicer|improve|good|fix it|sort out)\b/i.test(text) && w.length < 9);
}

export function isOversized(text: string): boolean {
  return text.length > 140 || /\b(everything|whole|entire|rewrite all)\b/i.test(text) || (text.match(/,| and then | and /gi)?.length ?? 0) >= 2;
}

/** The open request this one repeats, if any: most of its meaningful words are shared. */
export function findDuplicate(state: MockState, project: string, text: string): { ticket: string; title: string } | null {
  const mine = new Set(words(text));
  if (mine.size === 0) return null;
  for (const t of state.tickets) {
    if (t.project !== project || t.stage === 'published' || t.stage === 'cancelled') continue;
    const theirs = words(t.title);
    if (theirs.length === 0) continue;
    const shared = theirs.filter((w) => mine.has(w)).length;
    if (shared / theirs.length >= 0.75 && shared >= 2) return { ticket: t.id, title: t.title };
  }
  return null;
}

export function plan(state: MockState, project: string, text: string): Draft {
  const base = { id: nextId(state, 'DR'), project, text, created_at: iso(state, 0) };
  const dup = findDuplicate(state, project, text);
  if (dup !== null) return { ...base, state: 'ready', requests: [], duplicate_of: dup };
  if (isVague(text)) {
    return {
      ...base,
      state: 'question',
      questions: [
        {
          id: nextId(state, 'DQ'),
          text: 'What should be better about it?',
          options: [
            { id: 'look', label: 'How it looks', effect: 'The request becomes a change to colours and layout.' },
            { id: 'speed', label: 'How fast it is', effect: 'The request becomes a speed improvement, measured before and after.' },
            { id: 'other', label: 'Something else', effect: 'You write one more sentence.' },
          ],
          recommended: 'look',
        },
      ],
    };
  }
  if (isOversized(text)) {
    const parts = text
      .split(/,| and then | and |;/i)
      .map((p) => p.trim())
      .filter((p) => p.length > 3);
    const list = parts.length >= 2 ? parts : [text, 'Check the result'];
    return { ...base, state: 'ready', requests: list.slice(0, 8).map((p, i) => oneRequest(i + 1, p, 'standard')), duplicate_of: null };
  }
  return { ...base, state: 'ready', requests: [oneRequest(1, text, 'standard')], duplicate_of: null };
}

export function revise(state: MockState, draft: Draft, text: string): Draft {
  const next = plan(state, draft.project, text);
  return { ...next, id: draft.id };
}

// ---------------------------------------------------------------- onboard

export function onboardFor(project: Project): OnboardProposal {
  const name = project.folder.toLowerCase();
  if (name.includes('broken')) {
    return { state: 'failed', project: project.id, error: { code: 'onboard_failed', message: 'The build file names a tool that is not installed.' } };
  }
  const nothing = name.includes('docs') || name.includes('empty');
  const checks: OnboardCheck[] = nothing
    ? [
        { id: 'tests', label: 'Tests', result: { state: 'not_found' }, command: null },
        { id: 'lint', label: 'Lint', result: { state: 'not_found' }, command: null },
        { id: 'types', label: 'Type check', result: { state: 'not_found' }, command: null },
      ]
    : [
        { id: 'tests', label: 'Tests', result: { state: 'passes', summary: 'found, 212 pass' }, command: 'npm test' },
        { id: 'lint', label: 'Lint', result: { state: 'passes', summary: 'found, passes' }, command: 'npm run lint' },
        { id: 'types', label: 'Type check', result: { state: 'not_found' }, command: null },
      ];
  return {
    state: 'ready',
    project: project.id,
    checks,
    note: nothing ? 'Nothing checks changes to this project yet, so each request will say how it will be checked.' : 'No type check found.',
    nothing_checks: nothing,
    manifest: `schema = 1\nkey = "${project.key}"\ndefault_branch = "${project.default_branch}"\n`,
  };
}
