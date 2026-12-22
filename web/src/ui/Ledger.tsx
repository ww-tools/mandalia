import type { ReactNode } from 'react';
import { StateSign } from '../signs/index.tsx';
import { useWords } from '../words/index.ts';

/** Entries on ruled lines, as in a ledger. Never cards. */
export function RuledList({ label, children, quiet = false }: { label: string; children: ReactNode; quiet?: boolean }): React.JSX.Element {
  return (
    <ol aria-label={label} className={`ui-ruled${quiet ? ' ui-ruled--quiet' : ''}`}>
      {children}
    </ol>
  );
}

export type EntryState = 'needs_you' | 'stuck' | null;

export interface EntryProps {
  /** Line 1: the request, or the sentence. */
  title: ReactNode;
  /** Line 2: project, who, how long. */
  detail?: ReactNode;
  /** A drawn sign and the word, never colour alone. */
  state?: EntryState;
  /** Makes the whole entry one button. */
  onClick?: () => void;
  selected?: boolean;
  /** True when the entry opens and closes more detail below it (aria-expanded); otherwise it selects (aria-pressed). */
  opens?: boolean;
  /** A short fixed text at the left of the line, such as a time. */
  margin?: ReactNode;
  /** Replaces the detail line with content that is not a button (an opened command, for example). */
  children?: ReactNode;
}

/** The ledger line: two lines of text in a full-width button of at least 44 px. */
export function Entry({ title, detail, state = null, onClick, selected = false, opens = false, margin, children }: EntryProps): React.JSX.Element {
  const { t } = useWords();
  const body = (
    <>
      <span className="ui-entry__title">{title}</span>
      {(detail !== undefined || state !== null) && (
        <span className={`ui-entry__detail${state === null ? '' : ` ui-entry__detail--${state === 'stuck' ? 'stuck' : 'needs'}`}`}>
          {state !== null && <StateSign kind={state} />}
          {state !== null && <span className="ui-entry__state">{state === 'stuck' ? t('ui.state.stuck') : t('ui.state.needs_you')}</span>}
          {detail}
        </span>
      )}
    </>
  );
  return (
    <li className="ui-entry">
      {margin !== undefined && <span className="ui-entry__margin">{margin}</span>}
      <div className="ui-entry__main">
        {onClick === undefined ? (
          <div className="ui-entry__static">{body}</div>
        ) : (
          <button type="button" className="ui-entry__button" aria-pressed={opens ? undefined : selected}
            aria-expanded={opens ? selected : undefined} onClick={onClick}>
            {body}
          </button>
        )}
        {children}
      </div>
    </li>
  );
}
