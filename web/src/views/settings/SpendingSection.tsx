// Spending: the reserve, the ceilings and the shares (generated), and what has been used so far.
import { useStatus } from '../../app/status.tsx';
import { useFormat } from '../../format/useFormat.ts';
import { Meter } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { SectionFields } from './SectionFields.tsx';

export function SpendingSection(): React.JSX.Element {
  const { t } = useWords();
  const fmt = useFormat();
  const { status } = useStatus();
  const usage = status?.usage ?? [];
  return (
    <>
      {usage.length > 0 && (
        <section className="set-block" aria-labelledby="set-used">
          <h3 id="set-used">{t('settings.spending.now')}</h3>
          {usage.map((u) => (
            <Meter
              key={u.account}
              label={u.label}
              percent={u.unit.kind === 'percent' ? u.unit.used_percent : u.unit.kind === 'money' && u.unit.limit !== null && u.unit.limit.amount > 0 ? (u.unit.spent.amount / u.unit.limit.amount) * 100 : null}
              resets={u.resets_at === null ? null : fmt.date(u.resets_at)}
            />
          ))}
        </section>
      )}
      <SectionFields section="spending" />
    </>
  );
}
