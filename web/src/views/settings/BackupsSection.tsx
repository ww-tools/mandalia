// Backups: back up now, the list, Restore (which asks once and says what is replaced).
import { useRef, useState } from 'react';
import { useAction, useResource } from '../../api/hooks.ts';
import type { BackupInfo } from '../../api/types.ts';
import { useFormat } from '../../format/useFormat.ts';
import { StateSign } from '../../signs/index.tsx';
import { Button, ConfirmDialog, EmptyState, Entry, ErrorState, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { SectionFields } from './SectionFields.tsx';

export function BackupsSection({ onRestartNeeded }: { onRestartNeeded: () => void }): React.JSX.Element {
  const { t } = useWords();
  const fmt = useFormat();
  const { resource, reload } = useResource(async (c, signal) => (await c.call('GET /backups', { query: { limit: 200 }, signal })).items, [], { refreshOn: ['backup.'] });
  const make = useAction((c) => c.call('POST /backups'));
  const restore = useAction((c, id: string) => c.call('POST /backups/{id}/restore', { params: { id } }));
  const [asking, setAsking] = useState<BackupInfo | null>(null);
  const [restored, setRestored] = useState(false);
  const tried = useRef('');
  const putBack = (id: string): void => {
    if (restore.action.state === 'running') return;
    tried.current = id;
    void restore.run(id).then((r) => {
      if (r !== null) {
        setRestored(true);
        if (r.restart_needed) onRestartNeeded();
      }
    });
  };
  const backUp = (): void => {
    if (make.action.state === 'running') return;
    void make.run().then(reload);
  };

  let list: React.JSX.Element;
  if (resource.state === 'loading') list = <Loading />;
  else if (resource.state === 'error') list = <ErrorState error={resource.error} onRetry={reload} />;
  else if (resource.data.length === 0) list = <EmptyState sentence={t('settings.backups.empty')} action={{ label: t('settings.backups.now'), onClick: backUp }} />;
  else
    list = (
      <>
        <div className="set-actions">
          <Button variant="main" off={make.action.state === 'running'} onClick={backUp}>
            {make.action.state === 'running' ? t('settings.backups.working') : t('settings.backups.now')}
          </Button>
        </div>
        <RuledList label={t('settings.backups.list')}>
          {resource.data.map((b) => (
            <Entry
              key={b.id}
              margin={fmt.time(b.at)}
              title={`${b.kind === 'automatic' ? t('settings.backups.automatic') : t('settings.backups.manual')}, ${fmt.date(b.at)}`}
              detail={t('settings.backups.size', { mb: (b.size_bytes / 1_000_000).toFixed(1) })}
            >
              <div className="set-facts">
                <p className="set-state">
                  <StateSign kind={b.verified ? 'ok' : 'later'} />
                  <span>{b.verified ? t('settings.backups.verified') : t('settings.backups.unverified')}</span>
                </p>
                <div className="set-actions">
                  <Button
                    variant="second"
                    onClick={() => {
                      restore.reset();
                      setAsking(b);
                    }}
                  >
                    {t('settings.backups.restore')}
                    {' '}<span className="set-visually-hidden">{fmt.date(b.at)}</span>
                  </Button>
                </div>
              </div>
            </Entry>
          ))}
        </RuledList>
      </>
    );

  return (
    <>
      {make.action.state === 'done' && (
        <p className="set-result" role="status">
          {t('settings.backups.made')}
        </p>
      )}
      {make.action.state === 'failed' && <ErrorState error={make.action.error} onRetry={backUp} />}
      {restore.action.state === 'failed' && (
        <ErrorState
          error={restore.action.error}
          onRetry={() => {
            putBack(tried.current);
          }}
          handlers={{
            reload: () => {
              restore.reset();
              reload();
            },
          }}
        />
      )}
      {restored && (
        <p className="set-result" role="status">
          {t('settings.backups.restored')}
        </p>
      )}
      {list}
      <SectionFields section="backups" />
      {asking !== null && (
        <ConfirmDialog
          title={t('settings.backups.restore_title')}
          lose={t('settings.backups.restore_lose', { when: fmt.date(asking.at) })}
          confirmLabel={t('settings.backups.restore_confirm')}
          cancelLabel={t('settings.backups.keep')}
          onCancel={() => {
            setAsking(null);
          }}
          onConfirm={() => {
            const id = asking.id;
            setAsking(null);
            putBack(id);
          }}
        />
      )}
    </>
  );
}
