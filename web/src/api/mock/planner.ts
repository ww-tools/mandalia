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

function isVague(text: string): boolean {
  const w = text.trim().split(/\s+/);
  return w.length < 4 || (/\b(better|nicer|improve|good|fix it|sort out)\b/i.test(text) && w.length < 9);
}

function isOversized(text: string): boolean {
  return text.length > 140 || /\b(everything|whole|entire|rewrite all)\b/i.test(text) || (text.match(/,| and then | and /gi)?.length ?? 0) >= 2;
}

/** The open request this one repeats, if any: most of its meaningful words are shared. */
function findDuplicate(state: MockState, project: string, text: string): { ticket: string; title: string } | null {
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
          // The kernel names a question by its draft and place, and a choice by its place.
          id: `${base.id}.0`,
          text: 'What should be better about it?',
          options: [
            { id: '0', label: 'How it looks', effect: 'The request becomes a change to colours and layout.' },
            { id: '1', label: 'How fast it is', effect: 'The request becomes a speed improvement, measured before and after.' },
          ],
          recommended: '0',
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

/** The saved setup with the checks appended, in the kernel's format. */
export function withGates(text: string, checks: { id: string; run: string }[]): string {
  const blocks = checks.map((c) => `[[gate]]\nid = ${JSON.stringify(c.id)}\nstage = "full"\nrun = ${JSON.stringify(c.run)}`);
  return `${[text.trim(), ...blocks].join('\n\n')}\n`;
}

/** `noImage`: the image the project names is not on this computer, so its checks could not be tried. */
export function onboardFor(project: Project, noImage = false): OnboardProposal {
  const name = project.folder.toLowerCase();
  if (name.includes('broken')) {
    return { state: 'failed', project: project.id, error: { code: 'onboard_failed', message: 'The build file names a tool that is not installed.' } };
  }
  const nothing = name.includes('docs') || name.includes('empty');
  // The three kinds are always there; one that nothing was proposed for is named `no_<kind>`.
  const passes = { state: 'passes', summary: 'It ran and passed.' } as const;
  const found = (id: 'tests' | 'lint', label: string, command: string): OnboardCheck => ({ id, kind: id, label, result: passes, command });
  const missing = (kind: 'tests' | 'lint' | 'types', label: string): OnboardCheck => ({ id: `no_${kind}`, kind, label, result: { state: 'not_found' }, command: null });
  const checks: OnboardCheck[] = nothing
    ? [missing('tests', 'Tests'), missing('lint', 'Code style'), missing('types', 'Type check')]
    : [found('tests', 'Tests', 'npm test'), found('lint', 'Code style', 'npm run lint'), missing('types', 'Type check')];
  const why = 'It could not be run on this computer.';
  const gaps = 'Some kinds of check were not found, so changes are not checked that way.';
  const untried = 'Nothing could be tried, because what this project runs in is not on this computer.';
  return {
    state: 'ready',
    project: project.id,
    checks: noImage ? checks.map((c) => (c.command === null ? c : { ...c, result: { state: 'not_found', reason: why } })) : checks,
    ...(noImage ? { missing_image: 'node:24' } : {}),
    note: noImage ? untried : gaps,
    nothing_checks: nothing,
    manifest: withGates(
      `schema = 1\nkey = "${project.key}"\ndefault_branch = "${project.default_branch}"\n`,
      checks.flatMap((c) => (c.command === null ? [] : [{ id: c.id, run: c.command }])),
    ),
  };
}
