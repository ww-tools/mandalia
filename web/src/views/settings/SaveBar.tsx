// The save bar: what is waiting, Save and Discard, and what happened. Problems come back against their keys and are
// shown beside their fields; here they are also listed, with a way to the part of Settings that holds each one.
import { useNavigate } from '../../app/router.tsx';
import { Button, Dialog, ErrorState } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { useSettingsForm } from './form.tsx';

export function SaveBar({ current }: { current: string }): React.JSX.Element | null {
  const { t, tn, tk } = useWords();
  const navigate = useNavigate();
  const form = useSettingsForm();
  const s = form.saveState;
  const dirty = form.dirtyKeys.length;

  const confirm =
    form.confirming === null ? null : (
      <Dialog
        title={t('settings.confirm.title')}
        onClose={form.cancelConfirm}
        actions={
          <>
            <Button variant="main" data-autofocus="" onClick={form.cancelConfirm}>
              {t('settings.confirm.keep')}
            </Button>
            <Button variant="second" onClick={form.confirmSave}>
              {t('settings.confirm.save')}
            </Button>
          </>
        }
      >
        <p>{t('settings.confirm.lead')}</p>
        <ul>
          {form.confirming.map((c) => (
            <li key={c.label}>{t('settings.confirm.item', { label: c.label, consequence: c.consequence })}</li>
          ))}
        </ul>
      </Dialog>
    );

  if (dirty === 0 && s.state === 'idle' && !form.canUndoDiscard) return confirm;
  return (
    <section className="set-savebar" aria-label={t('settings.save')}>
      {dirty > 0 && (
        <p className="set-savebar__count" role="status">
          {tn('settings.dirty', dirty)}
        </p>
      )}
      {form.canUndoDiscard && (
        <div className="set-actions">
          <p role="status">{t('settings.discarded')}</p>
          <Button variant="second" autoFocus onClick={form.undoDiscard}>
            {t('settings.undo_discard')}
          </Button>
        </div>
      )}
      {s.state === 'saving' && <p role="status">{t('settings.saving')}</p>}
      {s.state === 'saved' && dirty === 0 && <p role="status">{s.restart ? t('settings.saved_restart') : t('settings.saved')}</p>}
      {s.state === 'invalid' && (
        <div role="alert" className="set-problems">
          <h3>{t('settings.problems.title')}</h3>
          <p>{t('settings.problems.body')}</p>
          <ul>
            {s.problems.map((p) => {
              const field = form.fieldOf(p.key);
              const where = field?.section;
              return (
                <li key={p.key}>
                  {field?.label ?? p.key}: {p.message}
                  {where !== undefined && where !== current && (
                    <Button
                      variant="text"
                      onClick={() => {
                        navigate(`/settings/${where}`);
                      }}
                    >
                      {t('settings.problems.go', { label: tk(`settings.section.${where}`) })}
                    </Button>
                  )}
                </li>
              );
            })}
          </ul>
        </div>
      )}
      {s.state === 'failed' && (
        <ErrorState
          error={s.error}
          onRetry={form.save}
          handlers={{
            reload: () => {
              void form.reload();
            },
          }}
        />
      )}
      {dirty > 0 && (
        <div className="set-actions">
          <Button variant="main" off={s.state === 'saving'} onClick={form.save}>
            {t('settings.save')}
          </Button>
          <Button variant="second" onClick={form.discard}>
            {t('settings.discard')}
          </Button>
        </div>
      )}
      {confirm}
    </section>
  );
}
