// Which drawn sign goes with which state. State is a sign plus words, never colour alone.
import type { StateSignKind } from '../../signs/index.tsx';
import type { AttemptState, CriterionState, RunState, ServiceState, StepState, WorkerState } from '../../api/types.ts';


export function attemptSign(s: AttemptState): StateSignKind {
  switch (s) {
    case 'succeeded':
      return 'ok';
    case 'failed':
      return 'stuck';
    case 'running':
    case 'cancelled':
      return 'later';
  }
}

export function runSign(s: RunState): StateSignKind {
  switch (s) {
    case 'succeeded':
      return 'ok';
    case 'failed':
      return 'stuck';
    case 'waiting':
      return 'needs_you';
    case 'pending':
    case 'running':
    case 'cancelled':
      return 'later';
  }
}

export function stepSign(s: StepState): StateSignKind {
  switch (s) {
    case 'succeeded':
      return 'ok';
    case 'failed':
      return 'stuck';
    case 'ready':
    case 'pending':
    case 'leased':
    case 'running':
    case 'skipped':
    case 'cancelled':
      return 'later';
  }
}

export function criterionSign(s: CriterionState['state']): StateSignKind {
  switch (s) {
    case 'passed':
      return 'ok';
    case 'failed':
      return 'stuck';
    case 'not_run':
    case 'skipped':
      return 'later';
  }
}

export function serviceSign(s: ServiceState['state']): StateSignKind {
  switch (s) {
    case 'running':
      return 'ok';
    case 'failing':
      return 'stuck';
    case 'starting':
    case 'stopped':
      return 'later';
  }
}

export function workerSign(s: WorkerState): StateSignKind {
  switch (s) {
    case 'idle':
    case 'busy':
      return 'ok';
    case 'offline':
      return 'stuck';
  }
}
