// Budget and metrics: the six numbers that say how well the work goes, the usage windows, and the same numbers by
// brief version and by effort.
import { useResource } from '../../api/hooks.ts';
import type { Effort, MetricRow, Metrics } from '../../api/types.ts';
import { useNavigate } from '../../app/router.tsx';
import { useFormat } from '../../format/useFormat.ts';
import { EmptyState, Meter } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { AdvancedPage, Await, Fact, Facts, useStamp } from './shared.tsx';
import { EFFORT_WORDS, ROLE_WORDS } from './words-maps.ts';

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
          m.by_brief.length === 0 && m.by_profile.length === 0 && m.usage_windows.length === 0 ? (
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
  const stamp = useStamp();
  const figure = useFigures();
  const role = (key: string): string => {
    const words = ROLE_WORDS[key];
    return words === undefined ? key : tk(words);
  };
  return (
    <>
      <Facts>
        <Fact label={t('advanced.metric.first_pass')}>{figure.share(m.total.first_pass_rate)}</Fact>
        <Fact label={t('advanced.metric.failures')}>{figure.share(m.total.work_failure_rate)}</Fact>
        <Fact label={t('advanced.metric.attempts')}>{figure.times(m.total.attempts_per_request)}</Fact>
        <Fact label={t('advanced.metric.cost')}>{figure.cost(m.total)}</Fact>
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

      <MetricTable title={t('advanced.by_role.title')} first={t('advanced.by_role.column')} rows={m.by_role} label={role} empty={t('advanced.by_role.empty')} />
      <MetricTable
        title={t('advanced.by_brief.title')}
        first={t('advanced.by_brief.column')}
        rows={m.by_brief}
        label={(k) => {
          const [name = '', mark = ''] = k.split(' ');
          return `${role(name)} ${mark}`;
        }}
        empty={t('advanced.by_brief.empty')}
      />
      <MetricTable title={t('advanced.by_effort.title')} first={t('advanced.by_effort.column')} rows={m.by_profile} label={(k) => (isEffort(k) ? tk(EFFORT_WORDS[k]) : k)} empty={t('advanced.by_effort.empty')} />

      <FilesTable rows={m.inputs} role={role} />
    </>
  );
}

/** How often each file handed to an agent was opened (spec 09). */
function FilesTable({ rows, role }: { rows: Metrics['inputs']; role: (key: string) => string }): React.JSX.Element {
  const { t } = useWords();
  const title = t('advanced.files.title');
  return (
    <>
      <h2 className="adv__section">{title}</h2>
      {rows.length === 0 ? (
        <p>{t('advanced.files.empty')}</p>
      ) : (
        <div className="adv-table__wrap" tabIndex={0} role="region" aria-label={title}>
          <table className="adv-table">
            <caption className="adv-table__caption">{title}</caption>
            <thead>
              <tr>
                <th scope="col">{t('advanced.files.column')}</th>
                <th scope="col">{t('advanced.files.role')}</th>
                <th scope="col">{t('advanced.files.given')}</th>
                <th scope="col">{t('advanced.files.opened')}</th>
                <th scope="col">{t('advanced.files.note')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((i) => (
                <tr key={`${i.role}-${i.name}`}>
                  <th scope="row">{i.name}</th>
                  <td>{role(i.role)}</td>
                  <td>{i.given}</td>
                  <td>{i.opened}</td>
                  <td>{i.unused ? t('advanced.files.unused') : ''}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}

/** How a figure reads; a rate or a cost with nothing to divide by says so. */
function useFigures() {
  const { t } = useWords();
  const format = useFormat();
  const none = t('advanced.metric.none');
  return {
    share: (rate: number | null): string => (rate === null ? none : t('advanced.metric.percent', { n: percent(rate) })),
    times: (n: number | null): string => (n === null ? none : t('advanced.metric.times', { n: n.toFixed(1) })),
    cost: (row: MetricRow): string => {
      if (row.cost_per_request === null) return none;
      const amount = format.money(row.cost_per_request);
      return row.cost_at_least ? t('advanced.metric.at_least', { amount }) : amount;
    },
  };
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
  const figure = useFigures();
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
                <th scope="col">{t('advanced.metric.failures')}</th>
                <th scope="col">{t('advanced.metric.attempts')}</th>
                <th scope="col">{t('advanced.metric.cost')}</th>
                <th scope="col">{t('advanced.metric.samples')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.key}>
                  <th scope="row">{label(r.key)}</th>
                  <td>{figure.share(r.first_pass_rate)}</td>
                  <td>{figure.share(r.work_failure_rate)}</td>
                  <td>{figure.times(r.attempts_per_request)}</td>
                  <td>{figure.cost(r)}</td>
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
