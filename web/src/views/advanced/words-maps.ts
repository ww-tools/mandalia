// Maps from the contract's unions to words keys. `Record<Union, WordKey>` means a new member of a union does not
// compile until it has words.
import type { Actor, AttemptState, CriterionState, Effort, RunState, Stage, StepState, WorkerState } from '../../api/types.ts';
import type { WordKey } from '../../words/index.ts';

export const STAGE_WORDS: Record<Stage, WordKey> = {
  asked: 'advanced.stage.asked',
  writing: 'advanced.stage.writing',
  checking: 'advanced.stage.checking',
  reviewing: 'advanced.stage.reviewing',
  published: 'advanced.stage.published',
  needs_you: 'advanced.stage.needs_you',
  stuck: 'advanced.stage.stuck',
  cancelled: 'advanced.stage.cancelled',
};

export const ROLE_WORDS: Record<string, WordKey> = {
  intake: 'advanced.role.intake',
  onboard: 'advanced.role.onboard',
  implement: 'advanced.role.implement',
  review: 'advanced.role.review',
  diagnose: 'advanced.role.diagnose',
  perform: 'advanced.role.perform',
};

export const ATTEMPT_WORDS: Record<AttemptState, WordKey> = {
  running: 'advanced.attempt.running',
  succeeded: 'advanced.attempt.succeeded',
  failed: 'advanced.attempt.failed',
  cancelled: 'advanced.attempt.cancelled',
};

export const RUN_WORDS: Record<RunState, WordKey> = {
  pending: 'advanced.run.pending',
  running: 'advanced.run.running',
  waiting: 'advanced.run.waiting',
  succeeded: 'advanced.run.succeeded',
  failed: 'advanced.run.failed',
  cancelled: 'advanced.run.cancelled',
};

export const STEP_WORDS: Record<StepState, WordKey> = {
  pending: 'advanced.step.pending',
  ready: 'advanced.step.ready',
  leased: 'advanced.step.leased',
  running: 'advanced.step.running',
  succeeded: 'advanced.step.succeeded',
  failed: 'advanced.step.failed',
  skipped: 'advanced.step.skipped',
  cancelled: 'advanced.step.cancelled',
};

export const WORKER_WORDS: Record<WorkerState, WordKey> = {
  idle: 'advanced.worker.idle',
  busy: 'advanced.worker.busy',
  offline: 'advanced.worker.offline',
};

export const EFFORT_WORDS: Record<Effort, WordKey> = {
  small: 'advanced.effort.small',
  standard: 'advanced.effort.standard',
  large: 'advanced.effort.large',
};

export const CRITERION_KIND_WORDS: Record<'command' | 'test' | 'artifact' | 'judgement', WordKey> = {
  command: 'advanced.criteria.kind.command',
  test: 'advanced.criteria.kind.test',
  artifact: 'advanced.criteria.kind.artifact',
  judgement: 'advanced.criteria.kind.judgement',
};

export const CRITERION_WORDS: Record<CriterionState['state'], WordKey> = {
  not_run: 'advanced.criteria.not_run',
  passed: 'advanced.criteria.passed',
  failed: 'advanced.criteria.failed',
  skipped: 'advanced.criteria.skipped',
};

export const OVERLAP_WORDS: Record<'skip' | 'queue' | 'allow', WordKey> = {
  skip: 'advanced.schedule.overlap.skip',
  queue: 'advanced.schedule.overlap.queue',
  allow: 'advanced.schedule.overlap.allow',
};

export const CATCH_UP_WORDS: Record<'none' | 'one' | 'all', WordKey> = {
  none: 'advanced.schedule.catch_up.none',
  one: 'advanced.schedule.catch_up.once',
  all: 'advanced.schedule.catch_up.all',
};

export function actorName(actor: Actor, you: string, engine: string): string {
  switch (actor.kind) {
    case 'role':
      return actor.name;
    case 'you':
      return you;
    case 'mandalia':
      return engine;
  }
}


