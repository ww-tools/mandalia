// Needs you: always above the board. The first item in full with its buttons; the rest as one line each,
// saying what kind each is (spec 14 section 4; U5: a question is answered with buttons).
import { useEffect, useRef, useState } from 'react';
import { useApi } from '../../api/context.tsx';
import { toApiError } from '../../api/errors.ts';
import type { ApiRequestError } from '../../api/errors.ts';
import type { ApprovalButton, Id, NeedsYouItem, StuckButton, TodoButton } from '../../api/types.ts';
import { StateSign } from '../../signs/index.tsx';
import { useNavigate } from '../../app/router.tsx';
import { useStatus } from '../../app/status.tsx';
import { useFormat } from '../../format/useFormat.ts';
import { Button, Choice, ConfirmDialog, ErrorState, Field } from '../../ui/index.ts';
import { tn, useWords } from '../../words/index.ts';
import type { WordKey } from '../../words/index.ts';

const RESTING_LINES = 3;

function leadKey(kind: NeedsYouItem['kind']): WordKey {
  switch (kind) {
    case 'question':
      return 'home.need.lead.question';
    case 'todo':
      return 'home.need.lead.todo';
    case 'stuck':
      return 'home.need.lead.stuck';
    case 'approval':
      return 'home.need.lead.approval';
  }
}

function openKey(kind: NeedsYouItem['kind']): WordKey {
  switch (kind) {
    case 'question':
      return 'home.need.answer';
    case 'todo':
      return 'home.need.do_it';
    case 'stuck':
      return 'home.need.read_it';
    case 'approval':
      return 'home.need.look';
  }
}

function lineText(item: NeedsYouItem): string {
  switch (item.kind) {
    case 'question':
      return item.text;
    case 'todo':
      return item.text;
    case 'stuck':
      return item.cause ?? item.tried[0] ?? item.ticket_title ?? '';
    case 'approval':
      return item.ticket_title ?? item.summary;
  }
}

interface NeedsYouProps {
  items: readonly NeedsYouItem[];
  onChanged: () => void;
}

export function NeedsYou({ items, onChanged }: NeedsYouProps): React.JSX.Element {
  const { t, tk } = useWords();
  const fmt = useFormat();
  const api = useApi();
  const navigate = useNavigate();
  const { refresh } = useStatus();
  const [shownId, setShownId] = useState<Id | null>(null);
  const [allRest, setAllRest] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<{ on: Id; error: ApiRequestError; retry: () => void } | null>(null);
  const [asking, setAsking] = useState<Id | null>(null);
  const [note, setNote] = useState('');
  const [confirmCancel, setConfirmCancel] = useState<NeedsYouItem | null>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const promoted = useRef(false);
  const live = useRef(true);
  const working = useRef(false);
  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);

  const shown = items.find((i) => i.id === shownId) ?? items[0];
  useEffect(() => {
    if (promoted.current) {
      promoted.current = false;
      heading.current?.focus();
    }
  }, [shown?.id]);

  if (shown === undefined) {
    return (
      <section className="home-need home-need--none" aria-label={t('home.need.region')}>
        <p className="home-need__none">{t('home.need.empty')}</p>
      </section>
    );
  }

  const rest = items.filter((i) => i.id !== shown.id);
  const restShown = allRest ? rest : rest.slice(0, RESTING_LINES);

  // Reads the list again: what a button that cannot repeat the action still does.
  const reread = (): void => {
    setFailure(null);
    onChanged();
    refresh();
  };

  const run = async (work: () => Promise<unknown>): Promise<void> => {
    // A second press while the first is still answering would answer twice.
    if (working.current) return;
    working.current = true;
    setBusy(true);
    setFailure(null);
    // It stays in view until the answer is in, so a failure is never hidden behind a newer item.
    setShownId(shown.id);
    try {
      await work();
      if (!live.current) return;
      setAsking(null);
      setNote('');
      setShownId(null);
      onChanged();
      refresh();
    } catch (e) {
      if (live.current) {
        const error = toApiError(e);
        setFailure({
          on: shown.id,
          error,
          retry: () => {
            void run(work);
          },
        });
        // Already answered or decided somewhere else.
        if (error.code === 'conflict') {
          onChanged();
          refresh();
        }
      }
    } finally {
      working.current = false;
      if (live.current) setBusy(false);
    }
  };

  const answerQuestion = (item: NeedsYouItem, option: string): void => {
    void run(() => api.call('POST /questions/{id}/answer', { params: { id: item.id }, body: { option } }));
  };
  const decide = (step: string, approved: boolean, text?: string): void => {
    void run(() => api.call('POST /approvals/{step}/decide', { params: { step }, body: { approved, ...(text === undefined || text.trim() === '' ? {} : { note: text.trim() }) } }));
  };

  const onApproval = (item: NeedsYouItem & { kind: 'approval' }, b: ApprovalButton): void => {
    switch (b.action) {
      case 'approve':
        decide(item.step, true);
        return;
      case 'show_change':
        if (item.ticket !== null) navigate(`/requests/${item.ticket}`);
        return;
      case 'ask_for_changes':
        // Not while a send is on its way: its "Try again" would send what was already left.
        if (working.current) return;
        setFailure(null);
        setAsking(item.id);
        return;
    }
  };
  const onStuck = (item: NeedsYouItem & { kind: 'stuck' }, b: StuckButton): void => {
    const ticket = item.ticket;
    if (ticket === null) return;
    switch (b.action) {
      case 'try_again':
        void run(() => api.call('POST /tickets/{id}/restart', { params: { id: ticket }, body: {} }));
        return;
      case 'change_request':
        navigate(`/requests/${ticket}`);
        return;
      case 'cancel':
        if (working.current) return;
        setFailure(null);
        setConfirmCancel(item);
        return;
    }
  };
  const onTodo = (item: NeedsYouItem, b: TodoButton): void => {
    answerQuestion(item, b.action === 'todo_skip' ? 'skip' : 'done');
  };

  let body: React.JSX.Element;
  switch (shown.kind) {
    case 'approval': {
      const item = shown;
      body = (
        <>
          <p className="home-need__text">{item.summary}</p>
          {asking === item.id ? (
            <div className="home-need__note">
              <Field
                label={t('home.need.note_label')}
                multiline
                rows={3}
                value={note}
                readOnly={busy}
                onChange={(e) => {
                  setNote(e.target.value);
                  setFailure(null);
                }}
              />
              <div className="home-need__buttons">
                <Button
                  variant="main"
                  onClick={() => {
                    decide(item.step, false, note);
                  }}
                >
                  {t('home.need.note_send')}
                </Button>
                <Button
                  variant="text"
                  onClick={() => {
                    if (working.current) return;
                    setAsking(null);
                    setFailure(null);
                  }}
                >
                  {t('home.need.note_cancel')}
                </Button>
              </div>
            </div>
          ) : (
            <div className="home-need__buttons">
              {item.buttons.map((b) => (
                <Button
                  key={b.action}
                  variant={b.action === 'approve' ? 'main' : b.action === 'show_change' ? 'second' : 'text'}
                  onNeed
                  onClick={() => {
                    onApproval(item, b);
                  }}
                >
                  {t(b.action === 'approve' ? 'home.need.approve' : b.action === 'show_change' ? 'home.need.show_change' : 'home.need.ask_changes')}
                </Button>
              ))}
            </div>
          )}
        </>
      );
      break;
    }
    case 'question': {
      const item = shown;
      body = (
        <>
          <p className="home-need__text">{item.text}</p>
          <Choice
            label={item.text}
            onNeed
            ifNothing={item.if_nothing === null ? null : { label: item.if_nothing.label, on: fmt.date(item.if_nothing.on) }}
            options={item.buttons.map((b) => ({ id: b.option, label: b.label, effect: b.effect, recommended: b.recommended }))}
            onPick={(id) => {
              answerQuestion(item, id);
            }}
          />
        </>
      );
      break;
    }
    case 'todo': {
      const item = shown;
      body = (
        <>
          <p className="home-need__text">{item.text}</p>
          <div className="home-need__buttons">
            {item.buttons.map((b) => (
              <Button
                key={b.action}
                variant={b.recommended ? 'main' : 'second'}
                onNeed
                onClick={() => {
                  onTodo(item, b);
                }}
              >
                {b.label}
              </Button>
            ))}
          </div>
        </>
      );
      break;
    }
    case 'stuck': {
      const item = shown;
      body = (
        <>
          <h4 className="home-need__sub">{t('home.need.tried')}</h4>
          <ul className="home-need__tried">
            {item.tried.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
          <div className="home-need__buttons">
            {(item.ticket === null ? [] : item.buttons).map((b) => (
              <Button
                key={b.action}
                variant={b.recommended ? 'main' : b.action === 'cancel' ? 'text' : 'second'}
                onNeed
                onClick={() => {
                  onStuck(item, b);
                }}
              >
                {t(b.action === 'try_again' ? 'home.need.try_again' : b.action === 'change_request' ? 'home.need.change_request' : 'home.need.cancel_request')}
              </Button>
            ))}
          </div>
        </>
      );
      break;
    }
  }

  return (
    <section className="home-need" aria-label={t('home.need.region')}>
      <div className="home-need__first">
        <h2 className="home-need__title">{tn('home.need.title', items.length)}</h2>
        <p className={`home-need__kind home-need__kind--${shown.kind}`}>
          <StateSign kind={shown.kind === 'stuck' ? 'stuck' : 'needs_you'} />
          <span>{tk(leadKey(shown.kind))}</span>
        </p>
        <h3 className="home-need__item" tabIndex={-1} ref={heading}>
          {shown.ticket_title}
          <span className="home-need__on">{shown.ticket_title === null ? t('home.need.on_project_start', { project: shown.project_name }) : ` ${t('home.need.on_project', { project: shown.project_name })}`}</span>
        </h3>
        {body}
        {busy && (
          <p role="status" className="home-need__busy">
            {t('home.need.working')}
          </p>
        )}
        {failure !== null && failure.on === shown.id && (
          <ErrorState
            error={failure.error}
            onRetry={failure.retry}
            handlers={{
              dismiss: () => {
                setFailure(null);
              },
              // This is Home already, so the button reads it again.
              go_home: reread,
              reload: reread,
            }}
          />
        )}
      </div>
      {rest.length > 0 && (
        <ol className="home-need__rest" aria-label={t('home.need.others')}>
          {restShown.map((item) => (
            <li key={item.id} className="home-need__line">
              <span className="home-need__line-text">
                <StateSign kind={item.kind === 'stuck' ? 'stuck' : 'needs_you'} />
                <i className={`home-need__kind home-need__kind--${item.kind}`}>{tk(leadKey(item.kind))}</i> {t('home.need.on_project', { project: item.project_name })}. {lineText(item)}
              </span>
              <Button
                variant="second"
                onNeed
                aria-label={`${tk(openKey(item.kind))}: ${tk(leadKey(item.kind))} ${t('home.need.on_project', { project: item.project_name })}`}
                onClick={() => {
                  promoted.current = true;
                  setShownId(item.id);
                  setAsking(null);
                  setFailure(null);
                }}
              >
                {tk(openKey(item.kind))}
              </Button>
            </li>
          ))}
          {!allRest && rest.length > RESTING_LINES && (
            <li className="home-need__line">
              <Button
                variant="text"
                onClick={() => {
                  setAllRest(true);
                }}
              >
                {tn('ui.entry.more', rest.length - RESTING_LINES)}
              </Button>
            </li>
          )}
        </ol>
      )}
      {confirmCancel !== null && (
        <ConfirmDialog
          title={t('home.need.cancel_title')}
          lose={t('home.need.cancel_lose', { title: confirmCancel.ticket_title ?? '' })}
          confirmLabel={t('home.need.cancel_confirm')}
          cancelLabel={t('home.need.cancel_keep')}
          onCancel={() => {
            setConfirmCancel(null);
          }}
          onConfirm={() => {
            const ticket = confirmCancel.ticket;
            setConfirmCancel(null);
            if (ticket !== null) void run(() => api.call('POST /tickets/{id}/cancel', { params: { id: ticket } }));
          }}
        />
      )}
    </section>
  );
}
