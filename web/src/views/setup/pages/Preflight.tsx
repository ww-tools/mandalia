// Checks only. Nothing is changed (spec 10 section 3.1).
import { EmptyState } from '../../../ui/index.ts';
import { useWords } from '../../../words/index.ts';
import type { Controller } from '../controller.ts';
import { CheckList } from '../Parts.tsx';
import { PageLayout } from '../PageLayout.tsx';
import { pageState } from '../model.ts';

export function PreflightPage({ ctl }: { ctl: Controller }): React.JSX.Element {
  const { t } = useWords();
  const record = ctl.step('preflight');
  const done = pageState(ctl.view, ctl.page) === 'done';
  const run = (): void => {
    ctl.work('setup.busy.checking', async () => {
      await ctl.runSteps(['preflight']);
      return undefined;
    });
  };
  const nothing = record.checks.length === 0 && ctl.busy === null && !ctl.autoPending;
  return (
    <PageLayout
      ctl={ctl}
      title={t('setup.page.preflight.title')}
      lead={t('setup.preflight.lead')}
      footer={{ main: done ? { label: t('setup.preflight.next'), onClick: ctl.next } : { label: t('setup.check_again'), onClick: run } }}
    >
      {nothing ? (
        <EmptyState sentence={t('setup.preflight.empty')} action={{ label: t('setup.preflight.run'), onClick: run }} />
      ) : (
        <CheckList label={t('setup.page.preflight.title')} checks={record.checks} />
      )}
    </PageLayout>
  );
}
