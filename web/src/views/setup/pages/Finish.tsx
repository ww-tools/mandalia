// Finish (spec 10 section 3.9): the test run as it happens, then what was made, what was left for later, and the
// keys that were stored with how to cancel each one.
import { EmptyState } from '../../../ui/index.ts';
import { useWords } from '../../../words/index.ts';
import type { WordKey } from '../../../words/index.ts';
import type { Controller } from '../controller.ts';
import { pageState } from '../model.ts';
import { CheckList, ProgressLog } from '../Parts.tsx';
import { PageLayout } from '../PageLayout.tsx';
import type { StepId } from '../types.ts';

const LEFT_FOR_LATER: Partial<Record<StepId, WordKey>> = {
  runtime: 'setup.page.runtime.title',
  forge: 'setup.page.forge.title',
  project: 'setup.page.project.title',
};

export function FinishPage({ ctl }: { ctl: Controller }): React.JSX.Element {
  const { t, tk } = useWords();
  const view = ctl.view;
  const record = ctl.step('prove');
  const done = pageState(view, ctl.page) === 'done';
  const run = (): void => {
    ctl.work('setup.busy.testing', async () => {
      await ctl.runSteps(['prove']);
      return undefined;
    });
  };
  const skipped = view.state.steps.flatMap((s) => {
    const key = LEFT_FOR_LATER[s.id];
    return s.status === 'skipped' && key !== undefined ? [key] : [];
  });
  const nothing = record.checks.length === 0 && ctl.busy === null && !view.job.running && !ctl.autoPending;
  return (
    <PageLayout
      ctl={ctl}
      title={t('setup.page.finish.title')}
      lead={t('setup.finish.lead')}
      footer={{ main: done ? { label: t('setup.finish.open'), onClick: ctl.finishSetup } : { label: t('setup.check_again'), onClick: run } }}
    >
      {nothing ? (
        <EmptyState sentence={t('setup.finish.empty')} action={{ label: t('setup.finish.run'), onClick: run }} />
      ) : (
        <>
          <ProgressLog job={view.job} label={t('setup.log.label')} />
          {record.checks.length > 0 && <CheckList label={t('setup.page.finish.title')} checks={record.checks} />}
        </>
      )}
      {done && (
        <>
          <p>
            {t('setup.finish.report')} <code>{view.report_path}</code>
          </p>
          {view.credentials.length > 0 && (
            <section aria-labelledby="setup-stored-title">
              <h2 id="setup-stored-title">{t('setup.finish.stored')}</h2>
              <ul className="setup-plan">
                {view.credentials.map((c) => (
                  <li key={`${c.kind}-${c.account}`}>{t('setup.finish.stored_line', { account: c.account, fingerprint: c.fingerprint, hint: c.revoke_hint })}</li>
                ))}
              </ul>
            </section>
          )}
          {skipped.length > 0 && (
            <section aria-labelledby="setup-later-title">
              <h2 id="setup-later-title">{t('setup.finish.left')}</h2>
              <p>{t('setup.finish.left_help')}</p>
              <ul className="setup-plan">
                {skipped.map((key) => (
                  <li key={key}>{tk(key)}</li>
                ))}
              </ul>
            </section>
          )}
        </>
      )}
    </PageLayout>
  );
}
