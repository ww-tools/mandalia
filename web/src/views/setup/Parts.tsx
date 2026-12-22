// Small parts the pages share: a tick box, a path field, a list of checks, a progress log, a problem box.
import { useEffect, useId, useRef } from 'react';
import type { ReactNode } from 'react';
import { StateSign } from '../../signs/index.tsx';
import type { StateSignKind } from '../../signs/index.tsx';
import { Button } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import type { Problem } from './problems.ts';
import type { Check, JobView, Verdict } from './types.ts';

export function Tick({ label, checked, onChange, describedBy }: { label: string; checked: boolean; onChange: (checked: boolean) => void; describedBy?: string }): React.JSX.Element {
  return (
    <label className="setup-tick">
      <input
        type="checkbox"
        checked={checked}
        aria-describedby={describedBy}
        onChange={(e) => {
          onChange(e.target.checked);
        }}
      />
      <span>{label}</span>
    </label>
  );
}

export interface PathFieldProps {
  label: string;
  value: string;
  onChange: (value: string) => void;
  help?: ReactNode;
  /** A sentence under the field when the text is not usable. */
  error?: string | null;
  /** The button beside the field. */
  action: { label: string; onClick: () => void; describedLabel?: string };
  /** A second button, such as Remove. */
  extra?: { label: string; onClick: () => void; ariaLabel: string };
}

/** A folder: a field to type in and a button beside it. A folder can always be typed instead of chosen (A18). */
export function PathField({ label, value, onChange, help, error = null, action, extra }: PathFieldProps): React.JSX.Element {
  const id = useId();
  const helpId = `${id}-help`;
  const errId = `${id}-error`;
  const describedBy = [help === undefined ? '' : helpId, error === null ? '' : errId].filter(Boolean).join(' ') || undefined;
  return (
    <div className="setup-path">
      <label htmlFor={id} className="ui-field__label">
        {label}
      </label>
      <div className="setup-path__row">
        <input
          id={id}
          type="text"
          className="ui-field__control ui-field__control--mono"
          value={value}
          autoComplete="off"
          spellCheck={false}
          aria-describedby={describedBy}
          aria-invalid={error === null ? undefined : true}
          onChange={(e) => {
            onChange(e.target.value);
          }}
        />
        <Button variant="second" onClick={action.onClick}>
          {action.label}
        </Button>
        {extra !== undefined && (
          <Button variant="text" aria-label={extra.ariaLabel} onClick={extra.onClick}>
            {extra.label}
          </Button>
        )}
      </div>
      {help !== undefined && (
        <p id={helpId} className="ui-field__help">
          {help}
        </p>
      )}
      {error !== null && (
        <p id={errId} className="ui-field__error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

const VERDICT_SIGN: Record<Verdict, StateSignKind> = { pass: 'ok', info: 'ok', warn: 'needs_you', fail: 'stuck', not_available: 'later' };

/** What a check found, as a ruled line: a drawn sign and its word, the title, the detail, and the fix. */
export function CheckList({ label, checks }: { label: string; checks: readonly Check[] }): React.JSX.Element {
  const { t, tk } = useWords();
  return (
    <ol className="setup-checks" aria-label={label}>
      {checks.map((c) => (
        <li key={c.id} className="setup-checks__item">
          <StateSign kind={VERDICT_SIGN[c.verdict]} />
          <div>
            <p className="setup-checks__title">
              <strong>{c.title}</strong> <span className={`setup-verdict setup-verdict--${c.verdict}`}>{tk(`setup.verdict.${c.verdict}`)}</span>
            </p>
            {c.detail !== '' && <p className="setup-checks__detail">{c.detail}</p>}
            {c.fix !== '' && (
              <p className="setup-checks__fix">
                <span>{t('setup.check.what_to_do')}</span> {c.fix}
              </p>
            )}
          </div>
        </li>
      ))}
    </ol>
  );
}

/** Live output while a step runs. It follows the newest line, and a keyboard can scroll it. */
export function ProgressLog({ job, label }: { job: JobView; label: string }): React.JSX.Element | null {
  const box = useRef<HTMLPreElement>(null);
  const lines = job.error !== '' && !job.running ? job.log.concat([job.error]) : job.log;
  useEffect(() => {
    const el = box.current;
    if (el !== null) el.scrollTop = el.scrollHeight;
  }, [lines.length]);
  if (lines.length === 0) return null;
  return (
    <pre ref={box} className="setup-log" tabIndex={0} aria-label={label} role="log">
      {lines.join('\n')}
    </pre>
  );
}

/** What happened, what it means, and the button for the fix (U4). */
export function ProblemBox({ problem }: { problem: Problem }): React.JSX.Element {
  return (
    <section className="ui-error setup-problem" role="alert">
      <h2 className="ui-error__happened">{problem.happened}</h2>
      <p className="ui-error__means">{problem.means}</p>
      {problem.fix !== undefined && (
        <Button variant="main" onClick={problem.fix.run}>
          {problem.fix.label}
        </Button>
      )}
    </section>
  );
}
