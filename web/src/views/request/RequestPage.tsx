// A request's page (spec 11-app 4.4): four stages in a row, one sentence for the one now happening, and when it has
// finished the plain result first, then Try it, then Undo this change. "Details" and "Show the change" are the two
// levels of detail, and the last.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ApiClient } from '../../api/client.ts';
import { toApiError } from '../../api/errors.ts';
import { useAction, useResource } from '../../api/hooks.ts';
import type { ActivityDetail, Actor, CriterionResult, Stage, TicketDetail } from '../../api/types.ts';
import { Link, useNavigate, useParams, useQuery } from '../../app/router.tsx';
import { useFormat } from '../../format/useFormat.ts';
import { StateSign } from '../../signs/index.tsx';
import type { StateSignKind } from '../../signs/index.tsx';
import { Button, ConfirmDialog, ErrorState, Loading } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import type { WordKey } from '../../words/index.ts';
import { NeedItem } from './NeedItem.tsx';
import './request.css';

const STAGES = ['writing', 'checking', 'reviewing', 'published'] as const;
type PipelineStage = (typeof STAGES)[number];
const STAGE_WORD: Record<PipelineStage, WordKey> = {
  writing: 'request.stage.writing',
  checking: 'request.stage.checking',
  reviewing: 'request.stage.reviewing',
  published: 'request.stage.published',
};

type Where = 'done' | 'now' | 'next';

/** Which of the four stages the request is at: -1 before the first, 4 when all are done. */
function stageIndex(t: Pick<TicketDetail, 'stage' | 'column'>): number {
  const stage: Stage = t.stage;
  switch (stage) {
    case 'asked':
    case 'cancelled':
      return -1;
    case 'writing':
      return 0;
    case 'checking':
      return 1;
    case 'reviewing':
      return 2;
    case 'published':
      return 4;
    case 'needs_you':
    case 'stuck':
      return t.column === 'checking' ? 1 : t.column === 'ready_for_you' ? 2 : 0;
  }
}

/** Only a web address is opened; anything else a service might report is not offered as a link. */
function safeWebUrl(url: string): string | null {
  try {
    const u = new URL(url);
    return u.protocol === 'http:' || u.protocol === 'https:' ? u.href : null;
  } catch {
    return null;
  }
}

function actorName(a: Actor | null): string | null {
  return a !== null && a.kind === 'role' ? a.name : null;
}

function criterionWords(r: CriterionResult): { key: WordKey; sign: StateSignKind } {
  switch (r.result.state) {
    case 'passed':
      return { key: 'request.done_when.passed', sign: 'ok' };
    case 'failed':
      return { key: 'request.done_when.failed', sign: 'later' };
    case 'not_run':
      return { key: 'request.done_when.not_run', sign: 'later' };
    case 'skipped':
      return { key: 'request.done_when.skipped', sign: 'later' };
  }
}

function criterionNote(r: CriterionResult): { result: string | null; reason: string | null } {
  switch (r.result.state) {
    case 'passed':
    case 'failed':
      return { result: r.result.evidence, reason: null };
    case 'skipped':
      return { result: null, reason: r.result.reason };
    case 'not_run':
      return { result: null, reason: null };
  }
}

function Stages({ ticket }: { ticket: TicketDetail }): React.JSX.Element {
  const { t, tk } = useWords();
  const now = stageIndex(ticket);
  return (
    <ol className="stages" aria-label={t('request.stages.label')}>
      {STAGES.map((name, i) => {
        const where: Where = i < now || now === 4 ? 'done' : i === now ? 'now' : 'next';
        const stuck = where === 'now' && ticket.stage === 'stuck';
        const needs = where === 'now' && ticket.stage === 'needs_you';
        const sign: StateSignKind = stuck ? 'stuck' : needs ? 'needs_you' : where === 'done' ? 'ok' : 'later';
        const word = stuck
          ? t('request.stage.stuck')
          : needs
            ? t('ui.state.needs_you')
            : where === 'done'
              ? t('request.stage.is_done')
              : where === 'now'
                ? t('request.stage.is_now')
                : t('request.stage.is_next');
        return (
          <li key={name} className={`stages__item stages__item--${where}`} aria-current={where === 'now' ? 'step' : undefined}>
            <span className="stages__name">{tk(STAGE_WORD[name])}</span>
            <span className="stages__state">
              <StateSign kind={sign} />
              <span>{word}</span>
            </span>
          </li>
        );
      })}
    </ol>
  );
}

/** How much of one file's changed lines is put on the page. */
const SHOWN_CHARS = 100_000;

function ChangeView({ id }: { id: string }): React.JSX.Element {
  const { t } = useWords();
  const { resource, reload } = useResource(
    async (c, signal) => {
      const [activity, diff] = await Promise.all([
        c.call('GET /activity', { query: { ticket: id, limit: 200 }, signal }),
        // The lines themselves are extra: without them the list of files still stands.
        c.call('GET /tickets/{id}/diff', { params: { id }, signal }).then(
          (d) => d.files,
          // none yet is an ordinary answer; anything else is said
          (e: unknown) => (toApiError(e).status === 404 ? [] : null),
        ),
      ]);
      return { lines: activity.items, diff };
    },
    [id],
  );
  if (resource.state === 'loading') return <Loading />;
  if (resource.state === 'error') return <ErrorState error={resource.error} onRetry={reload} />;
  const { lines, diff } = resource.data;
  const found = lines.map((l) => l.detail).find((d): d is Extract<ActivityDetail, { kind: 'change' }> => d !== null && d.kind === 'change');
  if (found === undefined) return <p className="request__quiet">{t('request.change.none')}</p>;
  return (
    <section aria-label={t('request.change.title')} className="change">
      <p>{found.summary}</p>
      {diff === null && <p className="request__quiet">{t('request.change.unread')}</p>}
      <ul className="change__files">
        {found.files.map((f) => {
          const patch = diff?.find((d) => d.path === f.path)?.patch;
          return (
            <li key={f.path}>
              {t('request.change.file', { path: f.path, added: f.added, removed: f.removed })}
              {patch !== undefined && patch !== '' && (
                <details>
                  <summary>{t('request.change.lines', { path: f.path })}</summary>
                  <pre className="change__patch" tabIndex={0} aria-label={t('request.change.lines_of', { path: f.path })}>
                    {patch.slice(0, SHOWN_CHARS)}
                  </pre>
                  {patch.length > SHOWN_CHARS && <p className="request__quiet">{t('request.change.cut')}</p>}
                </details>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function DoneWhen({ ticket, level }: { ticket: TicketDetail; level: 'plain' | 'details' }): React.JSX.Element | null {
  const { t, tk } = useWords();
  if (ticket.criteria.length === 0) return level === 'details' ? <p className="request__quiet">{t('request.details.none')}</p> : null;
  return (
    <ul className="done-when">
      {ticket.criteria.map((c) => {
        const w = criterionWords(c);
        const note = criterionNote(c);
        return (
          <li key={c.id} className="done-when__item">
            <span className="done-when__sentence">{c.sentence}</span>
            <span className="done-when__state">
              <StateSign kind={w.sign} />
              <span>{tk(w.key)}</span>
            </span>
            {level === 'details' && (
              <span className="done-when__how">
                {t('request.details.how', { how: c.detail })}
                {note.result !== null && ` ${t('request.details.result', { result: note.result })}`}
                {note.reason !== null && ` ${t('request.details.reason', { reason: note.reason })}`}
              </span>
            )}
          </li>
        );
      })}
    </ul>
  );
}

export function RequestPage(): React.JSX.Element {
  const { t } = useWords();
  const { since } = useFormat();
  const navigate = useNavigate();
  const { id = '' } = useParams();
  const query = useQuery();
  const wantChange = query.get('change') === '1';
  const { resource, reload } = useResource((c, signal) => c.call('GET /tickets/{id}', { params: { id }, signal }), [id], {
    refreshOn: ['ticket.', 'question.', 'approval.', 'step.'],
  });
  const [detailsOpen, setDetailsOpen] = useState(wantChange);
  const [changeOpen, setChangeOpen] = useState(wantChange);
  const [asking, setAsking] = useState(false);
  const title = useRef<HTMLHeadingElement>(null);

  const undo = useAction((c: ApiClient) => c.call('POST /tickets/{id}/undo', { params: { id } }));
  const cancel = useAction((c: ApiClient) => c.call('POST /tickets/{id}/cancel', { params: { id } }));
  const again = useAction((c: ApiClient) => c.call('POST /tickets/{id}/restart', { params: { id }, body: {} }));
  const working = useRef(false);
  const { reset: resetUndo } = undo;
  const { reset: resetCancel } = cancel;
  const { reset: resetAgain } = again;
  const forget = useCallback((): void => {
    resetUndo();
    resetCancel();
    resetAgain();
  }, [resetUndo, resetCancel, resetAgain]);
  // What failed on another request is never repeated on this one.
  useEffect(forget, [id, forget]);

  if (resource.state === 'loading') return <Loading />;
  if (resource.state === 'error') {
    return (
      <div className="request">
        <ErrorState error={resource.error} onRetry={reload} handlers={{ go_home: () => { navigate('/'); } }} />
      </div>
    );
  }
  const ticket = resource.data;
  const who = actorName(ticket.who);
  const sinceText = since(ticket.since);
  const meta = who === null ? t('request.meta.no_who', { project: ticket.project_name, since: sinceText }) : t('request.meta.with_who', { project: ticket.project_name, who, since: sinceText });
  const tryUrl = ticket.try_it === null ? null : safeWebUrl(ticket.try_it.url);
  const finished = ticket.stage === 'published';
  const cancelled = ticket.stage === 'cancelled';
  const failed = [undo, cancel, again].find((a) => a.action.state === 'failed');
  const failure = failed?.action.state === 'failed' ? failed.action.error : null;
  // One change at a time, and starting one puts an earlier failure away: only the latest is ever repeated.
  const once = async (work: () => Promise<void>): Promise<void> => {
    if (working.current) return;
    working.current = true;
    forget();
    try {
      await work();
    } finally {
      working.current = false;
    }
  };

  const doCancel = (): Promise<void> => {
    setAsking(false);
    return once(async () => {
      if ((await cancel.run()) !== null) reload();
    });
  };
  const doUndo = (): Promise<void> =>
    once(async () => {
      const made = await undo.run();
      if (made !== null) navigate(`/requests/${made.ticket.id}`);
    });
  const doAgain = (): Promise<void> =>
    once(async () => {
      if ((await again.run()) !== null) reload();
    });
  const retry = (): void => {
    if (failed === undo) void doUndo();
    else if (failed === cancel) void doCancel();
    else void doAgain();
  };

  return (
    <article className="request" aria-labelledby="request-title">
      <p className="request__back">
        <Link to="/">{t('request.back')}</Link>
      </p>
      <h1 id="request-title" ref={title} tabIndex={-1} className="request__title">
        {ticket.title}
      </h1>
      <p className="request__meta">{meta}</p>

      {finished && (
        <section className="request__result" aria-label={t('request.result.title')}>
          <h2>{t('request.result.title')}</h2>
          <p className="request__summary">{ticket.plain_summary ?? t('request.result.none')}</p>
          <div className="request__actions">
            {tryUrl !== null && (
              <a className="ui-btn ui-btn--main request__try" href={tryUrl} target="_blank" rel="noreferrer">
                {t('request.try_it')}
              </a>
            )}
            {ticket.undo.available && (
              <Button variant="second" onClick={() => void doUndo()} off={undo.action.state === 'running'}>
                {t('request.undo')}
              </Button>
            )}
          </div>
          {tryUrl !== null && <p className="request__quiet">{t('request.try_it.hint')}</p>}
          {ticket.undo.available && <p className="request__quiet">{t('request.undo.hint')}</p>}
          {!ticket.undo.available && 'filed' in ticket.undo && (
            <p className="request__quiet">
              {t('request.undo.filed')} <Link to={`/requests/${ticket.undo.filed}`}>{t('request.undo.open')}</Link>
            </p>
          )}
          {!ticket.undo.available && 'reason' in ticket.undo && <p className="request__quiet">{ticket.undo.reason}</p>}
        </section>
      )}

      <Stages ticket={ticket} />
      {!finished && (
        <p className="request__sentence" role="status" aria-live="polite" aria-label={t('request.sentence.region')}>
          {cancelled ? t('request.cancelled.sentence') : ticket.stage_sentence === '' ? t('request.sentence.none') : ticket.stage_sentence}
        </p>
      )}

      {ticket.needs_you.length > 0 && (
        <section className="request__needs" aria-label={t('request.needs.region')}>
          <h2>{t('request.needs.region')}</h2>
          <ol className="needs-list">
            {[...ticket.needs_you].sort((a, b) => a.asked_at.localeCompare(b.asked_at)).map((n) => (
              <NeedItem
                key={n.id}
                item={n}
                onResolved={() => {
                  // What was chosen here replaces a change that failed above.
                  forget();
                  reload();
                  title.current?.focus();
                }}
                onOwnPage
              />
            ))}
          </ol>
        </section>
      )}

      {cancelled && (
        <div className="request__actions">
          <Button onClick={() => void doAgain()} off={again.action.state === 'running'}>
            {t('request.cancelled.again')}
          </Button>
        </div>
      )}

      {ticket.criteria.length > 0 && (
        <section className="request__done-when" aria-label={t('request.done_when')}>
          <h2>{t('request.done_when')}</h2>
          <DoneWhen ticket={ticket} level="plain" />
        </section>
      )}

      <section className="request__details">
        <Button
          variant="text"
          aria-expanded={detailsOpen}
          aria-controls="request-details"
          onClick={() => { setDetailsOpen(!detailsOpen); }}
        >
          {t('request.details')}
        </Button>
        {detailsOpen && (
          <div id="request-details" className="request__details-body">
            <DoneWhen ticket={ticket} level="details" />
            <Button
              variant="second"
              aria-expanded={changeOpen}
              aria-controls="request-change"
              onClick={() => { setChangeOpen(!changeOpen); }}
            >
              {changeOpen ? t('request.change.hide') : t('request.change.show')}
            </Button>
            {changeOpen && (
              <div id="request-change">
                <ChangeView id={ticket.id} />
              </div>
            )}
          </div>
        )}
      </section>

      {failure !== null && (
        <ErrorState
          error={failure}
          onRetry={retry}
          handlers={{
            dismiss: forget,
            go_home: () => {
              navigate('/');
            },
            reload: () => {
              forget();
              reload();
            },
          }}
        />
      )}

      {!finished && !cancelled && (
        <p className="request__cancel">
          <Button variant="text" onClick={() => { forget(); setAsking(true); }}>
            {t('request.cancel')}
          </Button>
        </p>
      )}
      {asking && (
        <ConfirmDialog
          title={t('request.cancel.title')}
          lose={t('request.cancel.lose', { title: ticket.title })}
          confirmLabel={t('request.cancel.confirm')}
          cancelLabel={t('request.cancel.keep')}
          onCancel={() => { setAsking(false); }}
          onConfirm={() => void doCancel()}
        />
      )}
    </article>
  );
}
