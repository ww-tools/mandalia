// Asking for work (spec 11-app 4.3): the ask box, then the Planner's draft with Start / Change something / Cancel.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { ComponentProps, ReactNode, SyntheticEvent, RefObject } from 'react';
import { ApiRequestError, toApiError } from '../../api/errors.ts';
import { useApi } from '../../api/context.tsx';
import { useResource } from '../../api/hooks.ts';
import type { Draft, DraftQuestion, DraftRequest, Id, Project, TicketSummary } from '../../api/types.ts';
import { Link, useNavigate } from '../../app/router.tsx';
import { useStatus } from '../../app/status.tsx';
import { Button, Choice, ConfirmDialog, ErrorState, Field } from '../../ui/index.ts';
import { tn, useWords } from '../../words/index.ts';

type Phase =
  | { kind: 'idle' }
  | { kind: 'working' }
  | { kind: 'draft'; draft: Draft }
  /** The box holds a change to the draft, or the person's own answer to its question. */
  | { kind: 'revising'; draft: Draft; question?: DraftQuestion | undefined }
  | { kind: 'started'; tickets: TicketSummary[]; duplicates: TicketSummary[] };

interface Failure {
  error: unknown;
  retry: () => void;
  /** It was the words in the box that could not be sent: typing something else withdraws them. */
  words: boolean;
}

interface AskAreaProps {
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

// The draft the person is looking at, so that leaving the page or loading it again does not lose the plan.
const KEPT_DRAFT = 'mandalia.draft';

// What the person typed for it, which is not always the draft's own text (an answered question adds to that).
const KEPT_WORDS = 'mandalia.draft.words';

function keepDraft(id: Id | null, words = ''): void {
  try {
    if (id === null) {
      window.sessionStorage.removeItem(KEPT_DRAFT);
      window.sessionStorage.removeItem(KEPT_WORDS);
    } else {
      window.sessionStorage.setItem(KEPT_DRAFT, id);
      window.sessionStorage.setItem(KEPT_WORDS, words);
    }
  } catch {
    // a window that may not keep things: the draft then lasts as long as the page
  }
}

function keptDraft(): Id | null {
  try {
    return window.sessionStorage.getItem(KEPT_DRAFT);
  } catch {
    return null;
  }
}

function keptWords(): string {
  try {
    return window.sessionStorage.getItem(KEPT_WORDS) ?? '';
  } catch {
    return '';
  }
}

// Words on their way to the kernel: kept until it answers, so that loading the page again does not lose them.
const SENDING = 'mandalia.ask.sending';

interface Sending {
  text: string;
  as: 'new' | 'change' | 'answer';
  /** What the kernel was given: a draft that reads exactly so has them. */
  body: string;
}

function keepSending(sending: Sending | null): void {
  try {
    if (sending === null || sending.text === '') window.sessionStorage.removeItem(SENDING);
    else window.sessionStorage.setItem(SENDING, JSON.stringify(sending));
  } catch {
    // a window that may not keep things
  }
}

function keptSending(): Sending | null {
  try {
    return JSON.parse(window.sessionStorage.getItem(SENDING) ?? 'null') as Sending | null;
  } catch {
    return null;
  }
}

/** A draft that typing a new request would throw something away from. */
function hasPlan(draft: Draft): boolean {
  return !(draft.state === 'failed' || (draft.state === 'ready' && draft.duplicate_of !== null && draft.requests.length === 0));
}

// The id of the answer the page adds to every question; the kernel names its own by their place.
const OTHER = 'own';

/**
 * The Planner's answers and the person's own. The Planner's "Something else" would only send those two words, so the
 * one that opens the box takes its place, and its mark.
 */
function answers(q: DraftQuestion, other: string, effect: string): ComponentProps<typeof Choice>['options'] {
  const own = q.options.filter((o) => o.label.toLowerCase() === other.toLowerCase()).map((o) => o.id);
  return [
    ...q.options
      .filter((o) => !own.includes(o.id))
      .map((o) => ({ id: o.id, label: o.label, ...(o.effect === undefined ? {} : { effect: o.effect }), recommended: o.id === q.recommended })),
    { id: OTHER, label: other, effect, recommended: own.includes(q.recommended) },
  ];
}

// How a code host signs in is never one of these.
const AI_MODES: readonly string[] = ['api_key', 'subscription', 'cloud'];

export function AskArea({ projects, chosen, onChanged, rootRef, lead }: AskAreaProps): React.JSX.Element {
  const { t } = useWords();
  const api = useApi();
  const navigate = useNavigate();
  const { status, resume } = useStatus();
  const { resource: setup } = useResource((c, signal) => c.call('GET /setup', { signal }), [], { refreshOn: ['setup.', 'secret.'] });
  const noAi = setup.state === 'ready' && !setup.data.accounts.some((a) => AI_MODES.includes(a.mode));
  const [text, setText] = useState(() => keptSending()?.text ?? '');
  // A new request that waits for the person to say the plan in the box may be thrown away.
  const [replacing, setReplacing] = useState<{ old: Id; body: string } | null>(null);
  const [picked, setPicked] = useState<Id | null>(null);
  const [phase, setPhase] = useState<Phase>({ kind: 'idle' });
  const [failure, setFailure] = useState<Failure | null>(null);
  const [needText, setNeedText] = useState(false);
  const [asking, setAsking] = useState<Draft | null>(null);
  // Counted up to read the kept draft again.
  const [look, setLook] = useState(0);
  const typed = useRef(keptWords());
  // Words in the box that were not sent, put aside while the box is used for a change or an answer.
  const aside = useRef('');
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

  // The keyboard goes back to the box when the button that was pressed is taken away.
  const toBox = useCallback((): void => {
    rootRef.current?.querySelector('input')?.focus();
  }, [rootRef]);
  // One press at a time: a second press while the first is still answering must not start the request twice.
  const acting = useRef(false);

  const putAside = (draft: Draft): void => {
    const now = text.trim();
    aside.current = now === typed.current || now === draft.text ? '' : text;
  };

  const change = (draft: Draft): void => {
    // A plan that is being started cannot be changed: its failure would offer to start what was left.
    if (acting.current) return;
    setFailure(null);
    putAside(draft);
    setText(draft.text);
    setPhase({ kind: 'revising', draft });
    toBox();
  };

  useEffect(() => {
    const id = keptDraft();
    if (id === null) return;
    api
      .call('GET /drafts/{id}', { params: { id } })
      .then((draft) => {
        // What the person has done since counts for more than what was kept.
        if (!live.current) return;
        let next: Phase = { kind: 'draft', draft };
        const sending = keptSending();
        if (sending !== null && sending.as !== 'new') {
          if (draft.text === sending.body) {
            // The kernel had taken them after all. What was typed since stays.
            keepSending(null);
            setText((now) => (sending.body.endsWith(now.trim()) ? '' : now));
          } else if (sending.as === 'change') next = { kind: 'revising', draft };
          else if (draft.state === 'question') next = { kind: 'revising', draft, question: draft.questions[0] };
        }
        setPhase((p) => (p.kind === 'idle' ? next : p));
      })
      .catch((e: unknown) => {
        if (toApiError(e).status === 404) {
          keepDraft(null);
          return;
        }
        // The plan is still there: say so, rather than showing an empty box as if it were gone.
        if (live.current)
          setFailure({
            error: toApiError(e),
            words: false,
            retry: () => {
              setFailure(null);
              setLook((n) => n + 1);
            },
          });
      });
  }, [api, look]);

  const fail = useCallback((e: unknown, retry: () => void, words = false): void => {
    if (live.current) setFailure({ error: toApiError(e), retry, words });
  }, []);

  const send = useCallback(
    // `before` is what the box showed, and comes back if this fails; `old` is the draft that a new one replaces;
    // `words` are what the person now asks for, where this sends their own.
    async (body: string, revising: Draft | null, before: Phase, old: Id | null = null, words?: string): Promise<void> => {
      if (project === null) return;
      setFailure(null);
      setPhase({ kind: 'working' });
      try {
        const draft =
          revising === null
            ? await api.call('POST /drafts', { body: { project, text: body } })
            : await api.call('POST /drafts/{id}/revise', { params: { id: revising.id }, body: { text: body } });
        // Only now: until the kernel has them, the words that come back on Cancel are those of the plan still shown.
        if (words !== undefined) typed.current = words;
        keepDraft(draft.id, typed.current);
        keepSending(null);
        // Best effort: one that stays behind is pruned by the kernel.
        if (old !== null) void api.call('DELETE /drafts/{id}', { params: { id: old } }).catch(() => undefined);
        if (!live.current) return;
        // A change or an answer has gone: the box gets back what it held before, unless more was typed meanwhile.
        if (before.kind === 'revising') {
          const back = aside.current !== '' ? aside.current : before.question !== undefined ? typed.current : null;
          aside.current = '';
          if (back !== null) setText((now) => (body.endsWith(now.trim()) ? back : now));
        }
        setPhase({ kind: 'draft', draft });
      } catch (e) {
        if (!live.current) return;
        setPhase(before);
        fail(
          e,
          () => {
            void send(body, revising, before, old, words);
          },
          true,
        );
      }
    },
    [api, project, fail],
  );

  const sendNew = (words: string, old: Id | null): void => {
    keepSending({ text: words, as: 'new', body: words });
    void send(words, null, phase, old, words);
  };

  const onSubmit = (e: SyntheticEvent): void => {
    e.preventDefault();
    if (phase.kind === 'working' || acting.current) return;
    const words = text.trim();
    if (words === '') {
      setNeedText(true);
      return;
    }
    setNeedText(false);
    if (phase.kind === 'revising') {
      const { draft, question } = phase;
      const body = question === undefined ? words : `${draft.text} ${question.text} ${words}`;
      keepSending({ text: words, as: question === undefined ? 'change' : 'answer', body });
      // An answer is not what the person asked for: the words that come back on Cancel stay the request's own.
      void send(body, draft, phase, null, question === undefined ? words : undefined);
      return;
    }
    // A plan that is still here is not thrown away without a word (U6).
    const old = phase.kind === 'draft' ? (hasPlan(phase.draft) ? phase.draft.id : null) : phase.kind === 'idle' ? keptDraft() : null;
    if (old !== null) setReplacing({ old, body: words });
    else sendNew(words, null);
  };

  // A draft that is still being written is read again until it is ready.
  const drafting = phase.kind === 'draft' && phase.draft.state === 'drafting' ? phase.draft.id : null;
  useEffect(() => {
    if (drafting === null || phase.kind !== 'draft') return;
    const current = phase.draft;
    // set when what is shown changes, so an answer that is still on its way cannot bring a dropped draft back
    let stale = false;
    const timer = setTimeout(() => {
      api
        .call('GET /drafts/{id}', { params: { id: drafting } })
        .then((d) => {
          if (live.current && !stale) setPhase({ kind: 'draft', draft: d });
        })
        .catch((e: unknown) => {
          if (stale) return;
          // Retrying draws the same draft again, which starts the reading again.
          fail(e, () => {
            setFailure(null);
            if (live.current) setPhase({ kind: 'draft', draft: { ...current } });
          });
        });
    }, 800);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [api, drafting, fail, phase]);

  // When a draft or the result appears, move focus to its heading so a keyboard user lands on it.
  const shownKey = phase.kind === 'draft' ? `${phase.draft.id}:${phase.draft.state}` : phase.kind;
  useEffect(() => {
    // a plan that arrives under the open question must not take the keyboard out of it
    if (phase.kind === 'draft' && asking === null) panel.current?.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only when what is shown changes
  }, [shownKey]);

  const start = async (draft: Draft): Promise<void> => {
    if (acting.current) return;
    acting.current = true;
    setFailure(null);
    try {
      const res = await api.call('POST /drafts/{id}/start', { params: { id: draft.id } });
      if (!live.current) return;
      keepDraft(null);
      keepSending(null);
      setPhase({ kind: 'started', tickets: res.tickets, duplicates: res.duplicates });
      // The plan's own words go; anything else in the box was not sent and stays.
      setText((now) => (now.trim() === typed.current || now.trim() === draft.text ? '' : now));
      toBox();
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
      await api.call('DELETE /drafts/{id}', { params: { id: draft.id } }).catch((e: unknown) => {
        // One that is already gone (another window started or dropped it) is what was asked for.
        if (toApiError(e).status !== 404) throw e;
      });
      if (!live.current) return;
      keepDraft(null);
      keepSending(null);
      setPhase({ kind: 'idle' });
      // The words come back; anything typed since stays as it is.
      const words = typed.current === '' ? draft.text : typed.current;
      setText((now) => (now.trim() === '' ? words : now));
      toBox();
    } catch (e) {
      fail(e, () => {
        void cancel(draft);
      });
    } finally {
      acting.current = false;
    }
  };

  // Asks once before a plan is thrown away. A draft with no plan in it has nothing to lose.
  const askCancel = (draft: Draft): void => {
    if (acting.current) return;
    if (!hasPlan(draft)) {
      void cancel(draft);
      return;
    }
    setAsking(draft);
  };

  // What a button does when the action cannot simply be repeated: the lists and the draft are read again.
  const reread = (): void => {
    setFailure(null);
    onChanged();
    const id = keptDraft();
    if (id === null) return;
    api
      .call('GET /drafts/{id}', { params: { id } })
      .then((draft) => {
        if (live.current) setPhase({ kind: 'draft', draft });
      })
      .catch((e: unknown) => {
        if (!live.current) return;
        if (toApiError(e).status !== 404) {
          fail(e, reread);
          return;
        }
        keepDraft(null);
        setPhase({ kind: 'idle' });
      });
  };

  const answer = (draft: Draft, q: DraftQuestion, optionId: string): void => {
    const option = q.options.find((o) => o.id === optionId);
    if (option === undefined) return;
    void send(`${draft.text} ${q.text} ${option.label}.`, draft, phase);
  };

  const revising = phase.kind === 'revising';
  const asked = phase.kind === 'revising' ? phase.question : undefined;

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
        {phase.duplicates.map((repeated) => (
          <span key={repeated.id}>
            {' '}
            {t('home.draft.left_out', { title: repeated.title })}
          </span>
        ))}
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
            {status?.paused === true && (
              <>
                <p className="home-draft__nothing">{t('home.draft.paused')}</p>
                <Button
                  variant="second"
                  onClick={() => {
                    void resume();
                  }}
                >
                  {t('app.resume')}
                </Button>
              </>
            )}
            <Button
              variant="text"
              onClick={() => {
                askCancel(d);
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
                  void send(d.text, null, phase);
                },
              }}
            />
            <Button
              variant="second"
              onClick={() => {
                change(d);
              }}
            >
              {t('home.draft.change')}
            </Button>
            <Button
              variant="text"
              onClick={() => {
                askCancel(d);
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
                  options={answers(q, t('home.draft.other'), t('home.draft.other_effect'))}
                  onPick={(id) => {
                    if (id !== OTHER) {
                      answer(d, q, id);
                      return;
                    }
                    setFailure(null);
                    putAside(d);
                    setText('');
                    setPhase({ kind: 'revising', draft: d, question: q });
                    toBox();
                  }}
                />
              </>
            )}
            <p className="home-draft__nothing">{t('home.draft.question_nothing')}</p>
            <div className="home-draft__actions">
              <Button
                variant="second"
                onClick={() => {
                  change(d);
                }}
              >
                {t('home.draft.change')}
              </Button>
              <Button
                variant="text"
                onClick={() => {
                  askCancel(d);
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
            {dup !== null && d.requests.length === 0 ? (
              <>
                <h2 className="home-draft__heading" tabIndex={-1} ref={panel}>
                  {t('home.draft.duplicate', { title: dup.title })}
                </h2>
                <div className="home-draft__actions">
                  <Button
                    variant="main"
                    onClick={() => {
                      navigate(`/requests/${encodeURIComponent(dup.ticket)}`);
                    }}
                  >
                    {t('home.draft.duplicate_open')}
                  </Button>
                  <Button
                    variant="second"
                    onClick={() => {
                      change(d);
                    }}
                  >
                    {t('home.draft.change')}
                  </Button>
                  <Button
                    variant="text"
                    onClick={() => {
                      askCancel(d);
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
                {dup !== null && (
                  <p className="home-draft__nothing">
                    {t('home.draft.left_out', { title: dup.title })} <Link to={`/requests/${encodeURIComponent(dup.ticket)}`}>{t('home.draft.duplicate_open')}</Link>
                  </p>
                )}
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
                      change(d);
                    }}
                  >
                    {t('home.draft.change')}
                  </Button>
                  <Button
                    variant="text"
                    onClick={() => {
                      askCancel(d);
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
                setFailure((f) => (f?.words === true ? null : f));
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
            label={asked !== undefined ? t('home.ask.answer_label', { question: asked.text }) : revising ? t('home.ask.change_label') : t('home.ask.label')}
            placeholder={t('home.ask.placeholder')}
            value={text}
            error={needText ? t('home.ask.empty') : undefined}
            onChange={(e) => {
              setText(e.target.value);
              const sending = keptSending();
              if (sending !== null) keepSending({ ...sending, text: e.target.value });
              if (needText) setNeedText(false);
              setFailure((f) => (f?.words === true ? null : f));
            }}
          />
          <Button type="submit" variant="main">
            {asked !== undefined ? t('home.ask.answer_button') : revising ? t('home.ask.change_button') : t('home.ask.button')}
          </Button>
          {phase.kind === 'revising' && (
            <Button
              variant="text"
              onClick={() => {
                setFailure(null);
                setPhase({ kind: 'draft', draft: phase.draft });
                setText(aside.current);
                aside.current = '';
                keepSending(null);
              }}
            >
              {t('home.ask.change_cancel')}
            </Button>
          )}
        </div>
      </form>
      {noAi && (
        <p className="home-draft__nothing">
          {t('home.ask.no_ai')} <Link to="/settings/ai_provider">{t('home.ask.connect')}</Link>
        </p>
      )}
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
            // This is Home already, so the button reads it again.
            go_home: reread,
            reload: reread,
            dismiss: () => {
              setFailure(null);
            },
          }}
        />
      )}
      {!revising && result}
      {replacing !== null && (
        <ConfirmDialog
          title={t('home.draft.replace_title')}
          lose={t('home.draft.replace_lose')}
          confirmLabel={t('home.draft.replace_confirm')}
          cancelLabel={t('home.draft.replace_keep')}
          onCancel={() => {
            setReplacing(null);
          }}
          onConfirm={() => {
            const { old, body } = replacing;
            setReplacing(null);
            sendNew(body, old);
          }}
        />
      )}
      {asking !== null && (
        <ConfirmDialog
          title={t('home.draft.cancel_title')}
          lose={t('home.draft.cancel_lose')}
          confirmLabel={t('home.draft.cancel_confirm')}
          cancelLabel={t('home.draft.cancel_keep')}
          onCancel={() => {
            setAsking(null);
          }}
          onConfirm={() => {
            const draft = asking;
            setAsking(null);
            void cancel(draft);
          }}
        />
      )}
    </div>
  );
}
