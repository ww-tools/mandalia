// One thing that waits for the person: a question, a thing only they can do, an approval, or a stuck request.
// It is an entry on a ruled line, never a card. Used on the Needs you page and on a request's own page.
import { useEffect, useRef, useState } from 'react';
import { useApi } from '../../api/context.tsx';
import { toApiError } from '../../api/errors.ts';
import type { ApiRequestError } from '../../api/errors.ts';
import type { NeedsYouItem } from '../../api/types.ts';
import { useNavigate, Link } from '../../app/router.tsx';
import { StateSign } from '../../signs/index.tsx';
import { Button, Choice, ConfirmDialog, ErrorState, Field } from '../../ui/index.ts';
import { useFormat } from '../../format/useFormat.ts';
import { useWords } from '../../words/index.ts';

type Mode = 'choices' | 'approval_note' | 'stuck_change' | 'stuck_cancel';

interface NeedItemProps {
  item: NeedsYouItem;
  /** Called after the kernel accepted the answer, so the page can read its list again. */
  onResolved: () => void;
  /** Hides the line that names the request, when the item is shown on that request's own page. */
  onOwnPage?: boolean;
}

/**
 * Sends one change at a time. A failure keeps what was sent, so "Try again" sends exactly that again. When the
 * kernel says it was already answered or decided, the list is read again at once.
 */
function useSend(onResolved: () => void): { busy: boolean; failure: { error: ApiRequestError; retry: () => void } | null; forget: () => void; run: (work: () => Promise<unknown>) => void } {
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<{ error: ApiRequestError; retry: () => void } | null>(null);
  const working = useRef(false);
  const live = useRef(true);
  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);
  const send = async (work: () => Promise<unknown>): Promise<void> => {
    // A second press while the first is still answering would answer twice.
    if (working.current) return;
    working.current = true;
    setBusy(true);
    setFailure(null);
    try {
      await work();
      if (live.current) onResolved();
    } catch (e) {
      if (!live.current) return;
      const error = toApiError(e);
      setFailure({
        error,
        retry: () => {
          void send(work);
        },
      });
      if (error.code === 'conflict') onResolved();
    } finally {
      working.current = false;
      if (live.current) setBusy(false);
    }
  };
  return {
    busy,
    failure,
    forget: () => {
      setFailure(null);
    },
    run: (work) => {
      void send(work);
    },
  };
}

export function NeedItem({ item, onResolved, onOwnPage = false }: NeedItemProps): React.JSX.Element {
  const { t } = useWords();
  const { since, date } = useFormat();
  const navigate = useNavigate();
  const [mode, setMode] = useState<Mode>('choices');
  const [text, setText] = useState('');
  const { busy, failure, forget, run } = useSend(onResolved);
  const api = useApi();
  const request = item.ticket ?? item.id;
  const answer = (option: string): void => {
    run(() => api.call('POST /questions/{id}/answer', { params: { id: item.id }, body: { option } }));
  };
  const decide = (approved: boolean, note: string): void => {
    const step = item.kind === 'approval' ? item.step : '';
    run(() => api.call('POST /approvals/{step}/decide', { params: { step }, body: note === '' ? { approved } : { approved, note } }));
  };
  const restart = (change: string): void => {
    run(() => api.call('POST /tickets/{id}/restart', { params: { id: request }, body: change === '' ? {} : { change } }));
  };
  const cancel = (): void => {
    run(() => api.call('POST /tickets/{id}/cancel', { params: { id: request } }));
  };
  // Doing something else withdraws what failed: "Try again" must not repeat it afterwards. Nothing else can be
  // chosen while a send is on its way: its failure would arrive with a "Try again" for what was already left.
  const turn = (next: Mode): void => {
    if (busy) return;
    forget();
    setMode(next);
  };
  const type = (value: string): void => {
    if (busy) return;
    forget();
    setText(value);
  };

  const lead =
    item.kind === 'question'
      ? t('request.need.lead.question')
      : item.kind === 'todo'
        ? t('request.need.lead.todo')
        : item.kind === 'stuck'
          ? t('request.need.lead.stuck')
          : t('request.need.lead.approval');
  const about =
    item.ticket !== null && item.ticket_title !== null
      ? t('request.need.about', { title: item.ticket_title, project: item.project_name })
      : t('request.need.project_only', { project: item.project_name });

  let body: React.JSX.Element;
  switch (item.kind) {
    case 'question':
      body = (
        <>
          <p className="need__text">{item.text}</p>
          <Choice
            label={item.text}
            stacked
            options={item.buttons.map((b) => ({ id: b.option, label: b.label, effect: b.effect, recommended: b.recommended }))}
            ifNothing={item.if_nothing === null ? null : { label: item.if_nothing.label, on: date(item.if_nothing.on) }}
            onPick={(option) => {
              answer(option);
            }}
          />
        </>
      );
      break;
    case 'todo':
      body = (
        <>
          <p className="need__text">{item.text}</p>
          <Choice
            label={item.text}
            options={item.buttons.map((b) => ({ id: b.action, label: b.label, recommended: b.recommended }))}
            onPick={(picked) => {
              const id = picked;
              answer(id === 'todo_skip' ? 'skip' : 'done');
            }}
          />
        </>
      );
      break;
    case 'approval':
      body =
        mode === 'approval_note' ? (
          <form
            className="need__form"
            onSubmit={(e) => {
              e.preventDefault();
              decide(false, text.trim());
            }}
          >
            <Field multiline label={t('request.approval.note_label')} help={t('request.approval.note_help')} value={text} readOnly={busy} onChange={(e) => { type(e.target.value); }} />
            <div className="need__row">
              <Button type="submit" off={busy}>
                {t('request.approval.note_send')}
              </Button>
              <Button variant="second" off={busy} onClick={() => { turn('choices'); }}>
                {t('request.approval.note_back')}
              </Button>
            </div>
          </form>
        ) : (
          <>
            <p className="need__text">{item.summary}</p>
            <Choice
              label={item.ticket_title ?? item.summary}
              options={item.buttons.map((b) => ({ id: b.action, label: b.label, recommended: b.recommended }))}
              onPick={(picked) => {
                const id = picked;
                if (id === 'approve') decide(true, '');
                else if (id === 'ask_for_changes') turn('approval_note');
                else if (item.ticket !== null) navigate(`/requests/${item.ticket}?change=1`);
              }}
            />
          </>
        );
      break;
    case 'stuck': {
      const extra = item.cause !== null && !item.tried.includes(item.cause) ? [item.cause] : [];
      body = (
        <>
          <p className="need__tried-title">{t('request.need.tried')}</p>
          <p className="need__text">{[...item.tried, ...extra].join(' ')}</p>
          {mode === 'stuck_change' ? (
            <form
              className="need__form"
              onSubmit={(e) => {
                e.preventDefault();
                restart(text.trim());
              }}
            >
              <Field multiline label={t('request.stuck.change_label')} help={t('request.stuck.change_help')} value={text} readOnly={busy} onChange={(e) => { type(e.target.value); }} />
              <div className="need__row">
                <Button type="submit" off={busy || text.trim() === ''}>
                  {t('request.stuck.change_send')}
                </Button>
                <Button variant="second" off={busy} onClick={() => { turn('choices'); }}>
                  {t('request.stuck.change_back')}
                </Button>
              </div>
            </form>
          ) : (
            <Choice
              label={item.ticket_title ?? t('request.need.lead.stuck')}
              options={item.buttons.map((b) => ({ id: b.action, label: b.label, recommended: b.recommended }))}
              onPick={(picked) => {
                const id = picked;
                if (id === 'try_again') restart('');
                else if (id === 'change_request') turn('stuck_change');
                else turn('stuck_cancel');
              }}
            />
          )}
          {mode === 'stuck_cancel' && (
            <ConfirmDialog
              title={t('request.cancel.title')}
              lose={t('request.cancel.lose', { title: item.ticket_title ?? item.project_name })}
              confirmLabel={t('request.cancel.confirm')}
              cancelLabel={t('request.cancel.keep')}
              onCancel={() => { setMode('choices'); }}
              onConfirm={() => {
                setMode('choices');
                cancel();
              }}
            />
          )}
        </>
      );
      break;
    }
  }

  return (
    <li className="need" aria-busy={busy}>
      <div className="need__head">
        <span className="need__lead">
          {item.kind === 'stuck' && <StateSign kind="stuck" />}
          {item.kind !== 'stuck' && <StateSign kind="needs_you" />}
          <h3 className={`need__lead-words need__lead-words--${item.kind === 'stuck' ? 'stuck' : 'needs'}`}>{lead}</h3>
        </span>
        <span className="need__about">
          {onOwnPage ? item.project_name : about}
          {' · '}
          {t('request.need.asked', { since: since(item.asked_at) })}
        </span>
        {!onOwnPage && item.ticket !== null && (
          <Link to={`/requests/${item.ticket}`} className="need__open">
            {t('request.need.open')}
          </Link>
        )}
      </div>
      {body}
      {busy && (
        <p role="status" className="need__working">
          {t('request.need.working')}
        </p>
      )}
      {failure !== null && (
        <ErrorState
          error={failure.error}
          onRetry={failure.retry}
          handlers={{
            dismiss: forget,
            go_home: () => {
              navigate('/');
            },
            reload: () => {
              forget();
              onResolved();
            },
          }}
        />
      )}
    </li>
  );
}
