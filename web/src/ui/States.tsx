import type { ReactNode } from 'react';
import { describeError } from '../api/errors.ts';
import type { FixAction } from '../api/errors.ts';
import { toApiError } from '../api/errors.ts';
import { useWords } from '../words/index.ts';
import { Button } from './Button.tsx';

interface EmptyStateProps {
  /** One sentence that says what is missing and what to do first. */
  sentence: string;
  /** The one button for it. */
  action: { label: string; onClick: () => void };
  children?: ReactNode;
}

/** Every screen with nothing on it says what to do first and has one button for it (U4). */
export function EmptyState({ sentence, action, children }: EmptyStateProps): React.JSX.Element {
  return (
    <section className="ui-empty">
      <p className="ui-empty__sentence">{sentence}</p>
      <Button variant="main" onClick={action.onClick}>
        {action.label}
      </Button>
      {children}
    </section>
  );
}

type FixHandlers = Partial<Record<FixAction, () => void>>;

interface ErrorStateProps {
  /** An ApiRequestError, or anything thrown: unknown things are shown as "unexpected". */
  error: unknown;
  /** The fix for `retry` and `reload` when no specific handler is given, and the way on where the fix has no button here. */
  onRetry?: () => void;
  handlers?: FixHandlers;
}

/** Every error says what happened, what it means, and has a button for the fix where one exists (U4). */
export function ErrorState({ error, onRetry, handlers = {} }: ErrorStateProps): React.JSX.Element {
  const { t } = useWords();
  const api = toApiError(error);
  const view = describeError(api.serverCode);
  let onFix: (() => void) | undefined;
  if (view.fix !== null) {
    const specific = handlers[view.fix.action];
    onFix = specific ?? (view.fix.action === 'retry' || view.fix.action === 'reload' ? onRetry : undefined);
  }
  return (
    <section className="ui-error" role="alert">
      <h2 className="ui-error__happened">{view.happened}</h2>
      <p className="ui-error__means">{view.means}</p>
      {view.fix !== null && onFix !== undefined ? (
        <Button variant="main" onClick={onFix}>
          {view.fix.label}
        </Button>
      ) : (
        onRetry !== undefined && (
          <Button variant="main" onClick={onRetry}>
            {t('ui.try_again')}
          </Button>
        )
      )}
      {api.message !== '' && (
        <details className="ui-error__details">
          <summary>{t('error.title.details')}</summary>
          <p>{api.message}</p>
        </details>
      )}
    </section>
  );
}

/** A plain loading line for a view that is waiting for its data. */
export function Loading(): React.JSX.Element {
  const { t } = useWords();
  return (
    <p className="ui-loading" role="status">
      {t('ui.loading')}
    </p>
  );
}
