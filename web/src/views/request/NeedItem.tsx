// One thing that waits for the person: a question, a thing only they can do, an approval, or a stuck request.
// It is an entry on a ruled line, never a card. Used on the Needs you page and on a request's own page.
import { useState } from 'react';
import { useAction } from '../../api/hooks.ts';
import type { ApiClient } from '../../api/client.ts';
import type { NeedsYouItem } from '../../api/types.ts';
import { useNavigate, Link } from '../../app/router.tsx';
import { StateSign } from '../../signs/index.tsx';
import { Button, Choice, ConfirmDialog, ErrorState, Field } from '../../ui/index.ts';
import { useFormat } from '../../format/useFormat.ts';
import { useWords } from '../../words/index.ts';

type Mode = 'choices' | 'approval_note' | 'stuck_change' | 'stuck_cancel';

export interface NeedItemProps {
  item: NeedsYouItem;
  /** Called after the kernel accepted the answer, so the page can read its list again. */
  onResolved: () => void;
  /** Hides the line that names the request, when the item is shown on that request's own page. */
  onOwnPage?: boolean;
}

export function NeedItem({ item, onResolved, onOwnPage = false }: NeedItemProps): React.JSX.Element {
  const { t } = useWords();
  const { since, date } = useFormat();
  const navigate = useNavigate();
  const [mode, setMode] = useState<Mode>('choices');
  const [text, setText] = useState('');

  const answer = useAction((c: ApiClient, option: string) => c.call('POST /questions/{id}/answer', { params: { id: item.id }, body: { option } }));
  const step = item.kind === 'approval' ? item.step : '';
  const decide = useAction((c: ApiClient, approved: boolean, note: string) =>
    c.call('POST /approvals/{step}/decide', { params: { step }, body: note === '' ? { approved } : { approved, note } }),
  );
  const restart = useAction((c: ApiClient, change: string) =>
    c.call('POST /tickets/{id}/restart', { params: { id: item.ticket ?? item.id }, body: change === '' ? {} : { change } }),
  );
  const cancel = useAction((c: ApiClient) => c.call('POST /tickets/{id}/cancel', { params: { id: item.ticket ?? item.id } }));

  const failed = [answer, decide, restart, cancel].find((a) => a.action.state === 'failed');
  const failure = failed?.action.state === 'failed' ? failed.action.error : null;
  const busy = [answer, decide, restart, cancel].some((a) => a.action.state === 'running');

  const resolved = async (p: Promise<unknown>): Promise<void> => {
    if ((await p) !== null) onResolved();
  };
  const clearFailure = (): void => {
    answer.reset();
    decide.reset();
    restart.reset();
    cancel.reset();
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
              void resolved(answer.run(option));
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
              void resolved(answer.run(id === 'todo_skip' ? 'skip' : 'done'));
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
              void resolved(decide.run(false, text.trim()));
            }}
          >
            <Field multiline label={t('request.approval.note_label')} help={t('request.approval.note_help')} value={text} onChange={(e) => { setText(e.target.value); }} />
            <div className="need__row">
              <Button type="submit" disabled={busy}>
                {t('request.approval.note_send')}
              </Button>
              <Button variant="second" onClick={() => { setMode('choices'); }}>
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
                if (id === 'approve') void resolved(decide.run(true, ''));
                else if (id === 'ask_for_changes') setMode('approval_note');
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
                void resolved(restart.run(text.trim()));
              }}
            >
              <Field multiline label={t('request.stuck.change_label')} help={t('request.stuck.change_help')} value={text} onChange={(e) => { setText(e.target.value); }} />
              <div className="need__row">
                <Button type="submit" disabled={busy || text.trim() === ''}>
                  {t('request.stuck.change_send')}
                </Button>
                <Button variant="second" onClick={() => { setMode('choices'); }}>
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
                if (id === 'try_again') void resolved(restart.run(''));
                else if (id === 'change_request') setMode('stuck_change');
                else setMode('stuck_cancel');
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
                void resolved(cancel.run());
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
      {failure !== null && <ErrorState error={failure} onRetry={clearFailure} handlers={{ dismiss: clearFailure, go_home: () => { navigate('/'); } }} />}
    </li>
  );
}
