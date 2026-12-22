// What every page shares: the form on the left (title, lead, the page, the bottom row) and Setup notes on the right.
import { useEffect, useRef } from 'react';
import type { ReactNode } from 'react';
import { MarginLine, StateSign } from '../../signs/index.tsx';
import { Button } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { describeBusy } from './controller.ts';
import type { Controller } from './controller.ts';
import { pageIndex, pageState } from './model.ts';
import { ProblemBox } from './Parts.tsx';

export interface LiveItem {
  ok: boolean;
  text: string;
}

export interface LaterItem {
  text: string;
  /** A path or name, drawn in the literal face. */
  detail?: string;
}

export interface FooterSpec {
  main: { label: string; onClick: () => void };
  second?: { label: string; onClick: () => void };
}

export interface PageLayoutProps {
  ctl: Controller;
  title: string;
  lead?: string;
  footer: FooterSpec;
  /** What was checked as the person typed. */
  live?: readonly LiveItem[];
  /** What will be made at Install and not before. */
  later?: readonly LaterItem[];
  /** Replaces Setup notes (Make it yours shows a preview). */
  aside?: ReactNode;
  /** Hides a problem that is only "a check did not pass", where the page itself shows what to do. */
  quietChecks?: boolean;
  children: ReactNode;
}

/** The list on the right: what was checked, what will be made, and what has been changed so far. */
export function Notes({ ctl, live = [], later = [] }: { ctl: Controller; live?: readonly LiveItem[]; later?: readonly LaterItem[] }): React.JSX.Element {
  const { t } = useWords();
  const changes = ctl.view.changes;
  return (
    <aside className="setup-notes" aria-labelledby="setup-notes-title">
      <MarginLine left="30px" />
      <h2 id="setup-notes-title">{t('setup.notes.title')}</h2>
      {live.length > 0 && (
        <>
          <h3>{t('setup.notes.checked')}</h3>
          <ul className="setup-notes__list">
            {live.map((item) => (
              <li key={item.text}>
                <StateSign kind={item.ok ? 'ok' : 'needs_you'} />
                <span>{item.text}</span>
              </li>
            ))}
          </ul>
        </>
      )}
      {later.length > 0 && (
        <>
          <h3>{t('setup.notes.later')}</h3>
          <ul className="setup-notes__list">
            {later.map((item) => (
              <li key={item.text}>
                <StateSign kind="later" />
                <span>
                  {item.text}
                  {item.detail !== undefined && (
                    <>
                      {' '}
                      <code>{item.detail}</code>
                    </>
                  )}
                </span>
              </li>
            ))}
          </ul>
        </>
      )}
      <h3>{t('setup.notes.so_far')}</h3>
      {changes.length === 0 ? (
        <p className="setup-notes__none">{t('setup.notes.nothing_yet')}</p>
      ) : (
        <ul className="setup-notes__list">
          {changes.map((text, i) => (
            <li key={`${i}-${text}`}>
              <StateSign kind="ok" />
              <span>{text}</span>
            </li>
          ))}
        </ul>
      )}
      <p className="setup-notes__pin">{t('setup.notes.undo')}</p>
    </aside>
  );
}

export function PageLayout({ ctl, title, lead, footer, live, later, aside, quietChecks = false, children }: PageLayoutProps): React.JSX.Element {
  const { t } = useWords();
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    heading.current?.focus();
  }, []);
  const first = pageIndex(ctl.page.id) === 0;
  const canSkip = ctl.page.optional && pageState(ctl.view, ctl.page) === 'pending';
  return (
    <>
      <section className="setup-main" aria-labelledby="setup-title">
        <h1 id="setup-title" ref={heading} tabIndex={-1}>
          {title}
        </h1>
        {lead !== undefined && <p className="setup-lead">{lead}</p>}
        {ctl.problem !== null && !(quietChecks && ctl.problem.checks === true) && <ProblemBox problem={ctl.problem} />}
        <div className="setup-body">{children}</div>
        <p className="setup-status" role="status">
          {describeBusy(ctl.busy)}
        </p>
        {!first && (
          <p id="setup-back-note" className="setup-backnote">
            {t('setup.back.note')}
          </p>
        )}
        <div className="setup-footer">
          {!first && (
            <Button variant="text" aria-describedby="setup-back-note" onClick={ctl.back}>
              {t('setup.back')}
            </Button>
          )}
          <span className="setup-footer__space" />
          {canSkip && (
            <Button variant="second" onClick={ctl.skip}>
              {t('setup.skip')}
            </Button>
          )}
          {footer.second !== undefined && (
            <Button variant="second" onClick={footer.second.onClick}>
              {footer.second.label}
            </Button>
          )}
          <Button variant="main" aria-busy={ctl.busy !== null} onClick={footer.main.onClick}>
            {footer.main.label}
          </Button>
        </div>
      </section>
      {aside ?? <Notes ctl={ctl} {...(live === undefined ? {} : { live })} {...(later === undefined ? {} : { later })} />}
    </>
  );
}
