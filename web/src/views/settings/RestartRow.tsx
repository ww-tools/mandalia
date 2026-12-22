// "Restart to apply" with a Restart button, for the changes that need one.
import { useStatus } from '../../app/status.tsx';
import { useApi } from '../../api/context.tsx';
import { useAction } from '../../api/hooks.ts';
import { Button, ErrorState } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { useSettingsForm } from './form.tsx';


export function RestartRow({ pending, onRestarted }: { pending: boolean; onRestarted: () => void }): React.JSX.Element | null {
  const { t } = useWords();
  const api = useApi();
  const form = useSettingsForm();
  const { status, refresh } = useStatus();
  const restart = useAction(async () => {
    await api.call('POST /restart');
  });
  const bannerKeys = (status?.banners ?? []).flatMap((b) => (b.kind === 'restart_needed' ? b.keys : []));
  const keys = [...new Set([...form.restartKeys, ...bannerKeys])];
  const labels = keys.map((k) => form.fieldOf(k)?.label ?? k);
  const needed = keys.length > 0 || pending;
  if (!needed && restart.action.state !== 'done') return null;
  if (restart.action.state === 'done' && !needed) {
    return (
      <p className="set-result" role="status">
        {t('settings.restart.done')}
      </p>
    );
  }
  return (
    <section className="set-restart" aria-label={t('settings.restart_to_apply')}>
      <h2>{t('settings.restart_to_apply')}</h2>
      <p>{labels.length > 0 ? t('settings.restart.body', { labels: labels.join(', ') }) : t('settings.restart.body_plain')}</p>
      {restart.action.state === 'failed' && (
        <ErrorState
          error={restart.action.error}
          onRetry={() => {
            void restart.run();
          }}
        />
      )}
      <Button
        variant="main"
        aria-disabled={restart.action.state === 'running'}
        onClick={() => {
          if (restart.action.state === 'running') return;
          void restart.run().then((ok) => {
            if (ok !== null) {
              form.clearRestart();
              onRestarted();
              refresh();
            }
          });
        }}
      >
        {restart.action.state === 'running' ? t('settings.restart.working') : t('settings.restart')}
      </Button>
    </section>
  );
}
