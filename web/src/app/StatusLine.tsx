import { useFormat } from '../format/useFormat.ts';
import { tn, useWords } from '../words/index.ts';
import { useStatus } from './status.tsx';

/** The footer: workers busy, requests waiting, and spending against today's limit. */
export function StatusLine(): React.JSX.Element {
  const { t } = useWords();
  const fmt = useFormat();
  const { status } = useStatus();
  if (status === null) return <footer className="statusline" />;
  const { counts, spending_today: spend } = status;
  const busy = counts.workers_busy;
  const waiting = counts.waiting;
  const spent = spend.limit === null ? t('app.status.spent', { spent: fmt.money(spend.spent) }) : t('app.status.spent_of', { spent: fmt.money(spend.spent), limit: fmt.money(spend.limit) });
  const work = busy === 0 && waiting === 0 ? t('app.status.idle') : t('app.status.joined', { workers: tn('app.status.workers', busy), waiting: tn('app.status.waiting', waiting) });
  return (
    <footer className="statusline">
      {work} {spent}
    </footer>
  );
}
