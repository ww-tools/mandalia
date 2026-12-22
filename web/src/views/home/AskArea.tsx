// Asking for work (spec 11-app 4.3): the ask box, then the Planner's draft with Start / Change something / Cancel.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ReactNode, SyntheticEvent, RefObject } from 'react';
import { ApiRequestError, toApiError } from '../../api/errors.ts';
import { useApi } from '../../api/context.tsx';
import type { Draft, DraftQuestion, DraftRequest, Id, Project, TicketSummary } from '../../api/types.ts';
import { useNavigate } from '../../app/router.tsx';
import { useStatus } from '../../app/status.tsx';
import { Button, Choice, ErrorState, Field } from '../../ui/index.ts';
import { tn, useWords } from '../../words/index.ts';

type Phase =
  | { kind: 'idle' }
  | { kind: 'working' }
  | { kind: 'draft'; draft: Draft }
  | { kind: 'revising'; draft: Draft }
  | { kind: 'started'; tickets: TicketSummary[] };

interface Failure {
  error: unknown;
  retry: () => void;
}

export interface AskAreaProps {
  projects: readonly Project[];
  /** The project chosen in the top bar, or null for all. */
  chosen: Id | null;
  /** Called after something was added, so the board, Needs you and Activity read again. */
  onChanged: () => void;
  /** The frame element, so "Write the first request" can move focus into the box. */
  rootRef: RefObject<HTMLDivElement | null>;
  /** Placed on the line above the box, beside the project picker (the greeting). */
  lead?: ReactNode;
}

function DoneWhen({ request }: { request: DraftRequest }): React.JSX.Element {
  const { t } = useWords();
  return (
    <div className="home-draft__done">
      <h4 className="home-draft__sub">{t('home.draft.done_when')}</h4>
      <ul className="home-draft__list">
        {request.done_when.map((d) => (
          <li key={d.sentence}>{d.sentence}</li>
        ))}
      </ul>
      <details className="home-draft__details">
        <summary>{t('home.draft.details')}</summary>
        <dl className="home-draft__dl">
          {request.done_when.map((d) => (
            <div key={d.sentence}>
              <dt>{t(`home.draft.detail.${d.detail.kind}`)}</dt>
              <dd className="mono">{d.detail.text}</dd>
            </div>
          ))}
        </dl>
      </details>
    </div>
  );
}

function RequestBlock({ request, many }: { request: DraftRequest; many: boolean }): React.JSX.Element {
  const { t } = useWords();
  return (
    <li className="home-draft__request">
      {many && <p className="home-draft__order">{t('home.draft.order', { n: request.order })}</p>}
      <h3 className="home-draft__title">{request.title}</h3>
      <p>{request.summary}</p>
      <DoneWhen request={request} />
      <p className="home-draft__effort">{t('home.draft.effort', { effort: t(`home.draft.effort.${request.effort}`) })}</p>
    </li>
  );
}

export function AskArea({ projects, chosen, onChanged, rootRef, lead }: AskAreaProps): React.JSX.Element {
  const { t } = useWords();
  const api = useApi();
  const navigate = useNavigate();
  const { resume } = useStatus();
  const [text, setText] = useState('');
  const [picked, setPicked] = useState<Id | null>(null);
  const [phase, setPhase] = useState<Phase>({ kind: 'idle' });
  const [failure, setFailure] = useState<Failure | null>(null);
  const [needText, setNeedText] = useState(false);
  const panel = useRef<HTMLHeadingElement>(null);
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);

  const project: Id | null = chosen ?? (picked !== null && projects.some((p) => p.id === picked) ? picked : (projects[0]?.id ?? null));
  const showPicker = chosen === null && projects.length > 1;

  const fail = useCallback((e: unknown, retry: () => void): void => {
    if (live.current) setFailure({ error: toApiError(e), retry });
  }, []);

  const send = useCallback(
    async (body: string, revising: Draft | null): Promise<void> => {
      if (project === null) return;
      setFailure(null);
      setPhase({ kind: 'working' });
      try {
        const draft =
          revising === null
            ? await api.call('POST /drafts', { body: { project, text: body } })
            : await api.call('POST /drafts/{id}/revise', { params: { id: revising.id }, body: { text: body } });
        if (live.current) setPhase({ kind: 'draft', draft });
      } catch (e) {
        if (!live.current) return;
        setPhase(revising === null ? { kind: 'idle' } : { kind: 'revising', draft: revising });
        fail(e, () => {
          void send(body, revising);
        });
      }
    },
    [api, project, fail],
  );

  const onSubmit = (e: SyntheticEvent): void => {
    e.preventDefault();
    if (phase.kind === 'working') return;
    if (text.trim() === '') {
      setNeedText(true);
      return;
    }
    setNeedText(false);
    void send(text.trim(), phase.kind === 'revising' ? phase.draft : null);
  };

  // A draft that is still being written is read again until it is ready.
  const drafting = phase.kind === 'draft' && phase.draft.state === 'drafting' ? phase.draft.id : null;
  useEffect(() => {
    if (drafting === null || phase.kind !== 'draft') return;
    const current = phase.draft;
    const timer = setTimeout(() => {
      api
        .call('GET /drafts/{id}', { params: { id: drafting } })
        .then((d) => {
          if (live.current) setPhase({ kind: 'draft', draft: d });
        })
        .catch((e: unknown) => {
          // Retrying draws the same draft again, which starts the reading again.
          fail(e, () => {
            setFailure(null);
            if (live.current) setPhase({ kind: 'draft', draft: { ...current } });
          });
        });
    }, 800);
    return () => {
      clearTimeout(timer);
    };
  }, [api, drafting, fail, phase]);

  // When a draft or the result appears, move focus to its heading so a keyboard user lands on it.
  const shownKey = phase.kind === 'draft' ? `${phase.draft.id}:${phase.draft.state}` : phase.kind;
  useEffect(() => {
    if (phase.kind === 'draft') panel.current?.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only when what is shown changes
  }, [shownKey]);

  // One press at a time: a second press while the first is still answering must not start the request twice.
  const acting = useRef(false);

  const start = async (draft: Draft): Promise<void> => {
    if (acting.current) return;
    acting.current = true;
    setFailure(null);
    try {
      const res = await api.call('POST /drafts/{id}/start', { params: { id: draft.id } });
      if (!live.current) return;
      setPhase({ kind: 'started', tickets: res.tickets });
      setText('');
      onChanged();
    } catch (e) {
      fail(e, () => {
        void start(draft);
      });
    } finally {
      acting.current = false;
    }
  };

  const cancel = async (draft: Draft): Promise<void> => {
    if (acting.current) return;
    acting.current = true;
    setFailure(null);
    try {
      await api.call('DELETE /drafts/{id}', { params: { id: draft.id } });
      if (!live.current) return;
      setPhase({ kind: 'idle' });
      setText('');
    } catch (e) {
      fail(e, () => {
        void cancel(draft);
      });
    } finally {
      acting.current = false;
    }
  };

  const answer = (draft: Draft, q: DraftQuestion, optionId: string): void => {
    const option = q.options.find((o) => o.id === optionId);
    if (option === undefined) return;
    void send(`${draft.text} ${q.text} ${option.label}.`, draft);
  };

  const revising = phase.kind === 'revising';

  let result: React.JSX.Element | null = null;
  if (phase.kind === 'working') {
    result = (
      <p role="status" className="home-draft__status">
        {t('home.ask.working')}
      </p>
    );
  } else if (phase.kind === 'started') {
    const first = phase.tickets[0];
    result = (
      <p role="status" className="home-draft__status">
        {first === undefined ? '' : tn('home.draft.started', phase.tickets.length, { title: first.title })}
      </p>
    );
  } else if (phase.kind === 'draft') {
    const d = phase.draft;
    switch (d.state) {
      case 'drafting':
        result = (
          <section className="home-draft" aria-label={t('home.draft.region')}>
            <h2 className="home-draft__heading" tabIndex={-1} ref={panel}>
              {t('home.draft.reading')}
            </h2>
            <Button
              variant="text"
              onClick={() => {
                void cancel(d);
              }}
            >
              {t('home.draft.cancel')}
            </Button>
          </section>
        );
        break;
      case 'failed':
        result = (
          <section className="home-draft" aria-label={t('home.draft.region')}>
            <ErrorState
              error={new ApiRequestError(422, d.error)}
              handlers={{
                retry: () => {
                  void send(d.text, null);
                },
              }}
            />
            <Button
              variant="text"
              onClick={() => {
                void cancel(d);
              }}
            >
              {t('home.draft.cancel')}
            </Button>
          </section>
        );
        break;
      case 'question': {
        const q = d.questions[0];
        result = (
          <section className="home-draft" aria-label={t('home.draft.region')}>
            <h2 className="home-draft__heading" tabIndex={-1} ref={panel}>
              {t('home.draft.question_lead')}
            </h2>
            {q !== undefined && (
              <>
                <p className="home-draft__question">{q.text}</p>
                <Choice
                  label={q.text}
                  options={q.options.map((o) => ({ id: o.id, label: o.label, effect: o.effect, recommended: o.id === q.recommended }))}
                  onPick={(id) => {
                    answer(d, q, id);
                  }}
                />
              </>
            )}
            <p className="home-draft__nothing">{t('home.draft.question_nothing')}</p>
            <div className="home-draft__actions">
              <Button
                variant="second"
                onClick={() => {
                  setText(d.text);
                  setPhase({ kind: 'revising', draft: d });
                }}
              >
                {t('home.draft.change')}
              </Button>
              <Button
                variant="text"
                onClick={() => {
                  void cancel(d);
                }}
              >
                {t('home.draft.cancel')}
              </Button>
            </div>
          </section>
        );
        break;
      }
      case 'ready': {
        const dup = d.duplicate_of;
        result = (
          <section className="home-draft" aria-label={t('home.draft.region')}>
            {dup !== null ? (
              <>
                <h2 className="home-draft__heading" tabIndex={-1} ref={panel}>
                  {t('home.draft.duplicate', { title: dup.title })}
                </h2>
                <div className="home-draft__actions">
                  <Button
                    variant="main"
                    onClick={() => {
                      navigate(`/requests/${dup.ticket}`);
                    }}
                  >
                    {t('home.draft.duplicate_open')}
                  </Button>
                  <Button
                    variant="second"
                    onClick={() => {
                      setText(d.text);
                      setPhase({ kind: 'revising', draft: d });
                    }}
                  >
                    {t('home.draft.change')}
                  </Button>
                  <Button
                    variant="text"
                    onClick={() => {
                      void cancel(d);
                    }}
                  >
                    {t('home.draft.cancel')}
                  </Button>
                </div>
              </>
            ) : (
              <>
                <h2 className="home-draft__heading" tabIndex={-1} ref={panel}>
                  {tn('home.draft.heading', d.requests.length)}
                </h2>
                <ol className="home-draft__requests">
                  {d.requests.map((r) => (
                    <RequestBlock key={r.order} request={r} many={d.requests.length > 1} />
                  ))}
                </ol>
                <div className="home-draft__actions">
                  <Button
                    variant="main"
                    onClick={() => {
                      void start(d);
                    }}
                  >
                    {t('home.draft.start')}
                  </Button>
                  <Button
                    variant="second"
                    onClick={() => {
                      setText(d.text);
                      setPhase({ kind: 'revising', draft: d });
                    }}
                  >
                    {t('home.draft.change')}
                  </Button>
                  <Button
                    variant="text"
                    onClick={() => {
                      void cancel(d);
                    }}
                  >
                    {t('home.draft.cancel')}
                  </Button>
                </div>
              </>
            )}
          </section>
        );
        break;
      }
    }
  }

  return (
    <div ref={rootRef} className="home-ask">
      <form className="home-ask__form" onSubmit={onSubmit} noValidate>
        <div className="home-ask__top">
          {lead}
          {showPicker && (
          <div className="home-ask__project">
            <label htmlFor="home-ask-project" className="home-ask__project-label">
              {t('home.ask.project')}
            </label>
            <select
              id="home-ask-project"
              className="home-ask__select"
              value={project ?? ''}
              onChange={(e) => {
                setPicked(e.target.value);
              }}
            >
              {projects.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </div>
          )}
        </div>
        <div className="home-ask__row">
          <Field
            label={revising ? t('home.ask.change_label') : t('home.ask.label')}
            placeholder={t('home.ask.placeholder')}
            value={text}
            error={needText ? t('home.ask.empty') : undefined}
            onChange={(e) => {
              setText(e.target.value);
              if (needText) setNeedText(false);
            }}
          />
          <Button type="submit" variant="main">
            {revising ? t('home.ask.change_button') : t('home.ask.button')}
          </Button>
          {phase.kind === 'revising' && (
            <Button
              variant="text"
              onClick={() => {
                setPhase({ kind: 'draft', draft: phase.draft });
                setText('');
              }}
            >
              {t('home.ask.change_cancel')}
            </Button>
          )}
        </div>
      </form>
      {failure !== null && (
        <ErrorState
          error={failure.error}
          onRetry={failure.retry}
          handlers={{
            resume: () => {
              void resume().then(() => {
                setFailure(null);
              });
            },
            go_home: () => {
              setFailure(null);
            },
            dismiss: () => {
              setFailure(null);
            },
          }}
        />
      )}
      {!revising && result}
    </div>
  );
}
