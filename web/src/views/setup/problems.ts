// What went wrong, said in three parts (U4): what happened, what it means, and a button for the fix.
import { t } from '../../words/index.ts';
import { isWizardError } from './client.ts';
import type { JobErrorKind, JobView } from './types.ts';

export interface Problem {
  /** Set when the problem is only that a check did not pass; the checks on the page say the rest. */
  checks?: true;
  happened: string;
  means: string;
  /** The button for the fix, where one exists. */
  fix?: { label: string; run: () => void };
}

function withFix(base: Pick<Problem, 'happened' | 'means'>, retry: (() => void) | undefined): Problem {
  return retry === undefined ? base : { ...base, fix: { label: t('ui.try_again'), run: retry } };
}

/** A failed call that is not a lost connection (those are shown by the page that owns the connection). */
export function problemFromError(error: unknown, retry?: () => void): Problem {
  const message = isWizardError(error) ? error.message : '';
  const failure = isWizardError(error) ? error.failure : 'server';
  switch (failure) {
    case 'invalid':
      return { happened: t('setup.error.invalid.happened'), means: message === '' ? t('setup.error.invalid.means') : message };
    case 'busy':
      return withFix({ happened: t('setup.error.busy.happened'), means: t('setup.error.busy.means') }, retry);
    case 'missing':
      return withFix({ happened: t('setup.error.missing.happened'), means: t('setup.error.missing.means') }, undefined);
    case 'unreachable':
    case 'signed_out':
    case 'server':
      return withFix({ happened: t('setup.error.server.happened'), means: message === '' ? t('setup.error.server.means') : message }, retry);
  }
}

export function jobErrorKind(job: JobView): JobErrorKind {
  if (job.error_kind !== undefined) return job.error_kind;
  if (/administrator|elevat|permission/i.test(job.error)) return 'elevation_refused';
  if (/restart|sign out/i.test(job.error)) return 'restart_needed';
  if (/network|download|reach|connect/i.test(job.error)) return 'network';
  return 'other';
}

/** A step that ran and ended with an error of its own. */
export function problemFromJob(job: JobView, retry: () => void): Problem {
  switch (jobErrorKind(job)) {
    case 'elevation_refused':
      return withFix({ happened: t('setup.error.elevation.happened'), means: t('setup.error.elevation.means') }, retry);
    case 'restart_needed':
      return { happened: t('setup.error.restart.happened'), means: t('setup.error.restart.means') };
    case 'network':
      return withFix({ happened: t('setup.error.network.happened'), means: `${t('setup.error.network.means')} ${job.error}` }, retry);
    case 'other':
      return withFix({ happened: t('setup.error.step.happened'), means: job.error }, retry);
  }
}

/** A check that ran and did not pass: the checks themselves say what to do. */
export function problemFromChecks(retry: () => void): Problem {
  return { ...withFix({ happened: t('setup.error.checks.happened'), means: t('setup.error.checks.means') }, retry), checks: true };
}
