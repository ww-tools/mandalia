// History: the last versions of the settings, each with Restore.
import { useEffect, useRef, useState } from 'react';
import { useNavigate } from '../../app/router.tsx';
import { useAction, useResource } from '../../api/hooks.ts';
import type { ConfigHistoryEntry, ConfigValue } from '../../api/types.ts';
import { useFormat } from '../../format/useFormat.ts';
import { StateSign } from '../../signs/index.tsx';
import { Button, ConfirmDialog, EmptyState, Entry, ErrorState, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { useSettingsForm } from './form.tsx';

export function plain(v: ConfigValue, empty: string): string {
  if (v === null || v === '') return empty;
  if (Array.isArray(v)) return v.length === 0 ? empty : v.join(', ');
  return String(v);
}

export function HistorySection(): React.JSX.Element {
  const { t } = useWords();
  const fmt = useFormat();
  const navigate = useNavigate();
  const form = useSettingsForm();
  const { resource, reload } = useResource(async (c, signal) => (await c.call('GET /config/history', { query: { limit: 100 }, signal })).items, [], { refreshOn: ['config.'] });
  const restore = useAction((c, version: number) => c.call('POST /config/history/{version}/restore', { params: { version } }));
  const [asking, setAsking] = useState<ConfigHistoryEntry | null>(null);
  const [done, setDone] = useState(false);

  const tried = useRef(0);
  // Settings saved since the failure are newer than what was agreed to: it is not repeated over them.
  const { reset: resetRestore } = restore;
  useEffect(resetRestore, [form.version, resetRestore]);
  const putBack = (version: number): void => {
    if (restore.action.state === 'running') return;
    tried.current = version;
    void restore.run(version).then((r) => {
      if (r !== null) {
        form.adopt(r);
        setDone(true);
        reload();
      }
    });
  };

  if (resource.state === 'loading') return <Loading />;
  if (resource.state === 'error') return <ErrorState error={resource.error} onRetry={reload} />;
  if (resource.data.length === 0) {
    return (
      <EmptyState
        sentence={t('settings.history.empty')}
        action={{
          label: t('settings.history.empty_button'),
          onClick: () => {
            navigate('/settings/general');
          },
        }}
      />
    );
  }
  return (
    <>
      <p>{t('settings.history.intro')}</p>
      {done && (
        <p className="set-result" role="status">
          {t('settings.history.restored')}
        </p>
      )}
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
      <RuledList label={t('settings.section.history')}>
        {resource.data.map((h) => (
          <Entry key={h.version} title={h.summary} detail={t('settings.history.by', { when: `${fmt.date(h.at)} ${fmt.time(h.at)}`, who: h.who === 'you' ? t('settings.history.you') : t('settings.history.mandalia') })}>
            <div className="set-facts">
              {h.changes.map((c) => (
                <p key={c.key}>{t('settings.history.change', { label: c.label, from: plain(c.from, t('settings.empty_value')), to: plain(c.to, t('settings.empty_value')) })}</p>
              ))}
              {h.current ? (
                <p className="set-state">
                  <StateSign kind="ok" />
                  <span>{t('settings.history.now')}</span>
                </p>
              ) : (
                <div className="set-actions">
                  <Button
                    variant="second"
                    onClick={() => {
                      restore.reset();
                      setAsking(h);
                    }}
                  >
                    {t('settings.history.restore')}
                    {' '}<span className="set-visually-hidden">{h.summary}</span>
                  </Button>
                </div>
              )}
            </div>
          </Entry>
        ))}
      </RuledList>
      {asking !== null && (
        <ConfirmDialog
          title={t('settings.history.restore_title')}
          lose={t('settings.history.restore_lose')}
          confirmLabel={t('settings.history.restore_confirm')}
          cancelLabel={t('settings.history.keep')}
          onCancel={() => {
            setAsking(null);
          }}
          onConfirm={() => {
            const v = asking.version;
            setAsking(null);
            putBack(v);
          }}
        />
      )}
    </>
  );
}
