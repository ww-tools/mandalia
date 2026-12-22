// Advanced (A29, U8): the flags of this release, the raw configuration and the audit log of setting changes. All of it
// is read-only. The engine's own words are allowed here.
import { useNavigate } from '../../app/router.tsx';
import { useResource } from '../../api/hooks.ts';
import { useFormat } from '../../format/useFormat.ts';
import { Button, ErrorState, Loading } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { useSettingsForm } from './form.tsx';
import { plain } from './HistorySection.tsx';
import { SectionFields } from './SectionFields.tsx';

export function AdvancedSection(): React.JSX.Element {
  const { t } = useWords();
  const fmt = useFormat();
  const navigate = useNavigate();
  const form = useSettingsForm();
  const about = useResource((c, signal) => c.call('GET /about', { signal }), []);
  const history = useResource(async (c, signal) => (await c.call('GET /config/history', { query: { limit: 100 }, signal })).items, [], { refreshOn: ['config.'] });
  const raw = Object.entries(form.values)
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([k, v]) => `${k} = ${JSON.stringify(v)}`)
    .join('\n');
  return (
    <>
      <SectionFields section="advanced" />
      <section className="set-block" aria-labelledby="adv-flags">
        <h3 id="adv-flags">{t('settings.adv.flags_title')}</h3>
        <p className="set-note">{t('settings.adv.flags_note')}</p>
        {about.resource.state === 'loading' && <Loading />}
        {about.resource.state === 'error' && <ErrorState error={about.resource.error} onRetry={about.reload} />}
        {about.resource.state === 'ready' && (
          <dl className="set-flags">
            {Object.entries(about.resource.data.flags).map(([k, v]) => (
              <div key={k} className="set-flags__row">
                <dt>{k}</dt>
                <dd>{String(v)}</dd>
              </div>
            ))}
          </dl>
        )}
      </section>
      <section className="set-block" aria-labelledby="adv-raw">
        <h3 id="adv-raw">{t('settings.adv.raw_title')}</h3>
        <p className="set-note">{t('settings.adv.raw_note')}</p>
        <pre className="set-raw" tabIndex={0} aria-labelledby="adv-raw">
          {raw}
        </pre>
      </section>
      <section className="set-block" aria-labelledby="adv-audit">
        <h3 id="adv-audit">{t('settings.adv.audit_title')}</h3>
        {history.resource.state === 'loading' && <Loading />}
        {history.resource.state === 'error' && <ErrorState error={history.resource.error} onRetry={history.reload} />}
        {history.resource.state === 'ready' && history.resource.data.length === 0 && <p>{t('settings.adv.audit_empty')}</p>}
        {history.resource.state === 'ready' && history.resource.data.length > 0 && (
          <ol className="set-audit">
            {history.resource.data.map((h) => (
              <li key={h.version}>
                <p>{t('settings.adv.audit_line', { version: h.version, summary: h.summary, who: h.who, when: `${fmt.date(h.at)} ${fmt.time(h.at)}` })}</p>
                <ul>
                  {h.changes.map((c) => (
                    <li key={c.key}>{t('settings.adv.audit_key', { key: c.key, from: plain(c.from, ''), to: plain(c.to, '') })}</li>
                  ))}
                </ul>
              </li>
            ))}
          </ol>
        )}
      </section>
      <div className="set-actions">
        <Button
          variant="second"
          onClick={() => {
            navigate('/advanced');
          }}
        >
          {t('settings.advanced_views')}
        </Button>
      </div>
    </>
  );
}
