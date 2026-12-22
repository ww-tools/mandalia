// Budget and metrics: the six numbers that say how well the work goes, the usage windows, and the same numbers by
// brief version and by effort.
import { useResource } from '../../api/hooks.ts';
import type { Effort, MetricRow, Metrics } from '../../api/types.ts';
import { useNavigate } from '../../app/router.tsx';
import { useFormat } from '../../format/useFormat.ts';
import { EmptyState, Meter } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { AdvancedPage, Await, Fact, Facts, useStamp } from './shared.tsx';
import { EFFORT_WORDS } from './words-maps.ts';

function isEffort(key: string): key is Effort {
  return key === 'small' || key === 'standard' || key === 'large';
}

export function percent(rate: number): number {
  return Math.round(rate * 100);
}

export function BudgetView(): React.JSX.Element {
  const { t } = useWords();
  const navigate = useNavigate();
  const { resource, reload } = useResource((c, signal) => c.call('GET /metrics', { signal }), [], { refreshOn: ['ticket.', 'budget.'] });
  return (
    <AdvancedPage heading={t('advanced.budget')} current="budget" intro={t('advanced.budget.intro')}>
      <Await resource={resource} onRetry={reload}>
        {(m) =>
          m.by_brief_version.length === 0 && m.by_effort.length === 0 && m.usage_windows.length === 0 ? (
            <EmptyState
              sentence={t('advanced.budget.empty')}
              action={{
                label: t('advanced.budget.empty.button'),
                onClick: () => {
                  navigate('/');
                },
              }}
            />
          ) : (
            <MetricsBody metrics={m} />
          )
        }
      </Await>
    </AdvancedPage>
  );
}

function MetricsBody({ metrics: m }: { metrics: Metrics }): React.JSX.Element {
  const { t, tk } = useWords();
  const format = useFormat();
  const stamp = useStamp();
  return (
    <>
      <Facts>
        <Fact label={t('advanced.metric.first_pass')}>{t('advanced.metric.percent', { n: percent(m.first_pass_rate) })}</Fact>
        <Fact label={t('advanced.metric.attempts')}>{t('advanced.metric.times', { n: m.attempts_per_change.toFixed(1) })}</Fact>
        <Fact label={t('advanced.metric.cost')}>{format.money(m.cost_per_merge)}</Fact>
        <Fact label={t('advanced.metric.queue')}>{t('advanced.metric.minutes', { n: Math.round(m.queue_age_seconds / 60) })}</Fact>
        <Fact label={t('advanced.metric.flake')}>{t('advanced.metric.percent', { n: percent(m.flake_rate) })}</Fact>
        <Fact label={t('advanced.metric.self_work')}>{t('advanced.metric.percent', { n: percent(m.self_work_share) })}</Fact>
      </Facts>

      <h2 className="adv__section">{t('advanced.usage.title')}</h2>
      {m.usage_windows.length === 0 ? (
        <p>{t('advanced.usage.empty')}</p>
      ) : (
        <ul className="adv-usage">
          {m.usage_windows.map((w) => (
            <li key={`${w.account}-${w.label}`} className="adv-usage__item">
              <Meter label={w.label} percent={w.used_percent} resets={w.resets_at === null ? null : stamp(w.resets_at)} />
              <p className="adv__sentence">{t('advanced.usage.hold', { n: w.hold_at_percent })}</p>
            </li>
          ))}
        </ul>
      )}

      <MetricTable title={t('advanced.by_brief.title')} first={t('advanced.by_brief.column')} rows={m.by_brief_version} label={(k) => k} empty={t('advanced.by_brief.empty')} />
      <MetricTable title={t('advanced.by_effort.title')} first={t('advanced.by_effort.column')} rows={m.by_effort} label={(k) => (isEffort(k) ? tk(EFFORT_WORDS[k]) : k)} empty={t('advanced.by_effort.empty')} />
    </>
  );
}

interface MetricTableProps {
  title: string;
  first: string;
  rows: readonly MetricRow[];
  label: (key: string) => string;
  empty: string;
}

function MetricTable({ title, first, rows, label, empty }: MetricTableProps): React.JSX.Element {
  const { t } = useWords();
  const format = useFormat();
  return (
    <>
      <h2 className="adv__section">{title}</h2>
      {rows.length === 0 ? (
        <p>{empty}</p>
      ) : (
        <div className="adv-table__wrap" tabIndex={0} role="region" aria-label={title}>
          <table className="adv-table">
            <caption className="adv-table__caption">{title}</caption>
            <thead>
              <tr>
                <th scope="col">{first}</th>
                <th scope="col">{t('advanced.metric.first_pass')}</th>
                <th scope="col">{t('advanced.metric.attempts')}</th>
                <th scope="col">{t('advanced.metric.cost')}</th>
                <th scope="col">{t('advanced.metric.samples')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.key}>
                  <th scope="row">{label(r.key)}</th>
                  <td>{t('advanced.metric.percent', { n: percent(r.first_pass_rate) })}</td>
                  <td>{t('advanced.metric.times', { n: r.attempts_per_change.toFixed(1) })}</td>
                  <td>{format.money(r.cost_per_merge)}</td>
                  <td>{r.samples}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}
