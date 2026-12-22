// Pieces the Advanced views share: the page with its section links, the loading/error switch, a state sign with its
// word, and the time stamp. Everything a person reads comes from the words table.
import type { ReactNode } from 'react';
import { ErrorState, Loading } from '../../ui/index.ts';
import { useApi } from '../../api/context.tsx';
import type { Resource } from '../../api/hooks.ts';
import { Link, useNavigate } from '../../app/router.tsx';
import { useFormat } from '../../format/useFormat.ts';
import { StateSign } from '../../signs/index.tsx';
import type { StateSignKind } from '../../signs/index.tsx';
import { useWords } from '../../words/index.ts';
import type { WordKey } from '../../words/index.ts';
import { Button } from '../../ui/index.ts';

export type SectionId = 'overview' | 'tickets' | 'runs' | 'services' | 'schedules' | 'budget' | 'system';

interface Section {
  id: SectionId;
  to: string;
  label: WordKey;
}

export const SECTIONS: readonly Section[] = [
  { id: 'overview', to: '/advanced', label: 'advanced.nav.overview' },
  { id: 'tickets', to: '/advanced/tickets', label: 'advanced.tickets' },
  { id: 'runs', to: '/advanced/runs', label: 'advanced.runs' },
  { id: 'services', to: '/advanced/services', label: 'advanced.services' },
  { id: 'schedules', to: '/advanced/schedules', label: 'advanced.schedules' },
  { id: 'budget', to: '/advanced/budget', label: 'advanced.budget' },
  { id: 'system', to: '/advanced/system', label: 'advanced.system' },
];

interface AdvancedPageProps {
  /** The page heading. */
  heading: string;
  current: SectionId;
  children: ReactNode;
  /** One line under the heading that says what the page is for. */
  intro?: string;
}

/** Heading, the way back to the simple views, the links between Advanced views, then the page. */
export function AdvancedPage({ heading, current, children, intro }: AdvancedPageProps): React.JSX.Element {
  const { t, tk } = useWords();
  const navigate = useNavigate();
  return (
    <div className="adv">
      <div className="adv__top">
        <nav aria-label={t('advanced.nav.label')} className="adv__nav">
          <ul className="adv__links">
            {SECTIONS.map((s) => (
              <li key={s.id}>
                {s.id === current ? (
                  <span className="adv__link adv__link--current" aria-current="page">
                    {tk(s.label)}
                  </span>
                ) : (
                  <Link to={s.to} className="adv__link">
                    {tk(s.label)}
                  </Link>
                )}
              </li>
            ))}
          </ul>
        </nav>
        <Button
          variant="text"
          onClick={() => {
            navigate('/');
          }}
        >
          {t('advanced.back')}
        </Button>
      </div>
      <h1 className="adv__heading">{heading}</h1>
      {intro !== undefined && <p className="adv__intro">{intro}</p>}
      {children}
    </div>
  );
}

interface AwaitProps<T> {
  resource: Resource<T>;
  onRetry: () => void;
  children: (data: T) => ReactNode;
}

/** Loading while it loads, the error state (with its fix button) when it fails, the page when it is ready. */
export function Await<T>({ resource, onRetry, children }: AwaitProps<T>): React.JSX.Element {
  switch (resource.state) {
    case 'loading':
      return <Loading />;
    case 'error':
      return <Failure error={resource.error} onRetry={onRetry} />;
    case 'ready':
      return <>{children(resource.data)}</>;
  }
}

interface MarkProps {
  kind: StateSignKind;
  /** The word beside the sign: state is never shown by the sign alone. */
  label: string;
}

export function Mark({ kind, label }: MarkProps): React.JSX.Element {
  return (
    <span className="adv-mark">
      <StateSign kind={kind} />
      <span className="adv-mark__word">{label}</span>
    </span>
  );
}

/** A day and a time, in the person's own clock choice. */
export function useStamp(): (iso: string) => string {
  const format = useFormat();
  return (iso: string): string => {
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return format.time(iso);
    const day = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short' }).format(d);
    return `${day}, ${format.time(iso)}`;
  };
}

export function Stamp({ iso }: { iso: string }): React.JSX.Element {
  const stamp = useStamp();
  return <time dateTime={iso}>{stamp(iso)}</time>;
}

/** A label and its value, as one ruled row of a facts list. */
export function Fact({ label, children }: { label: string; children: ReactNode }): React.JSX.Element {
  return (
    <div className="adv-fact">
      <dt className="adv-fact__label">{label}</dt>
      <dd className="adv-fact__value">{children}</dd>
    </div>
  );
}

export function Facts({ children }: { children: ReactNode }): React.JSX.Element {
  return <dl className="adv-facts">{children}</dl>;
}

/**
 * An error with its fix button. `go_home` goes to the Advanced overview, `repair` to the System view, `resume` resumes
 * the work and tries again, and `dismiss` tries again: none of these views can carry on without what it asked for.
 * After a change that failed, give `onDismiss` (puts the error away) and `onReload` (reads again), so that only
 * "Try again" and "Resume" repeat the change.
 */
export function Failure({ error, onRetry, onDismiss, onReload }: { error: unknown; onRetry: () => void; onDismiss?: () => void; onReload?: () => void }): React.JSX.Element {
  const navigate = useNavigate();
  const api = useApi();
  return (
    <ErrorState
      error={error}
      onRetry={onRetry}
      handlers={{
        go_home: () => {
          navigate('/advanced');
        },
        repair: () => {
          navigate('/advanced/system');
        },
        dismiss: onDismiss ?? onRetry,
        reload: onReload ?? onRetry,
        resume: () => {
          void api
            .call('POST /resume')
            .catch(() => undefined)
            .finally(onRetry);
        },
      }}
    />
  );
}
