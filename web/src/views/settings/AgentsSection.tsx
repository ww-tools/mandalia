// Agents (spec 12 section 6): each role by its app name, what it does and may touch, the effort it uses, the account
// and model behind it, and how it is doing. The model of each effort is a generated field below.
import { useResource } from '../../api/hooks.ts';
import type { RoleInfo } from '../../api/types.ts';
import { useFormat } from '../../format/useFormat.ts';
import { EmptyState, Entry, ErrorState, Loading, RuledList } from '../../ui/index.ts';
import { hasWord, useWords } from '../../words/index.ts';
import { SectionFields } from './SectionFields.tsx';

function Role({ role }: { role: RoleInfo }): React.JSX.Element {
  const { t, tk } = useWords();
  const may = role.may.map((m) => (hasWord(`settings.agents.may.${m}`) ? tk(`settings.agents.may.${m}`) : m.replace(/_/g, ' ')));
  const d = role.doing;
  const format = useFormat();
  let each: string | null = null;
  if (d.attempts_per_request !== null && d.cost_per_request !== null) {
    const amount = format.money(d.cost_per_request);
    const tries = d.attempts_per_request.toFixed(1);
    each = d.cost_at_least ? t('settings.agents.per_request_at_least', { tries, amount }) : t('settings.agents.per_request', { tries, amount });
  }
  return (
    <Entry title={role.name} detail={role.does}>
      <div className="set-facts">
        <p>{t('settings.agents.effort', { effort: tk(`settings.agents.effort.${role.effort}`) })}</p>
        <p>{role.workspace === 'read_write' ? t('settings.agents.writes') : t('settings.agents.reads')}</p>
        <p>{role.network === 'open' ? t('settings.agents.net_open') : t('settings.agents.net_none')}</p>
        {may.length > 0 && <p>{t('settings.agents.may', { list: may.join(', ') })}</p>}
        <p>{role.account === null || role.model === null ? t('settings.agents.no_account') : t('settings.agents.account', { account: role.account, model: role.model })}</p>
        <p>{d.first_pass_rate === null ? t('settings.agents.doing_none', { attempts: d.attempts }) : t('settings.agents.doing', { percent: Math.round(d.first_pass_rate * 100), attempts: d.attempts })}</p>
        {each !== null && <p>{each}</p>}
        <p>{t('settings.agents.limits', { turns: role.numbers.max_turns, minutes: role.numbers.timeout_minutes })}</p>
      </div>
    </Entry>
  );
}

export function AgentsSection(): React.JSX.Element {
  const { t } = useWords();
  const { resource, reload } = useResource(async (c, signal) => (await c.call('GET /roles', { query: { limit: 100 }, signal })).items, []);
  let list: React.JSX.Element;
  if (resource.state === 'loading') list = <Loading />;
  else if (resource.state === 'error') list = <ErrorState error={resource.error} onRetry={reload} />;
  else if (resource.data.length === 0) list = <EmptyState sentence={t('settings.agents.empty')} action={{ label: t('settings.agents.reload'), onClick: reload }} />;
  else
    list = (
      <RuledList label={t('settings.agents.title')}>
        {resource.data.map((r) => (
          <Role key={r.id} role={r} />
        ))}
      </RuledList>
    );
  return (
    <>
      {list}
      <SectionFields section="agents" />
    </>
  );
}
