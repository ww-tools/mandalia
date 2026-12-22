import { useWords } from '../../../words/index.ts';
import type { Controller } from '../controller.ts';
import { PageLayout } from '../PageLayout.tsx';

/** The first page. Nothing has been done, so it says what will be, and has one button for the first step. */
export function Welcome({ ctl }: { ctl: Controller }): React.JSX.Element {
  const { t } = useWords();
  const view = ctl.view;
  const release = view.release;
  const plan = ['setup.welcome.plan.check', 'setup.welcome.plan.engine', 'setup.welcome.plan.folders', 'setup.welcome.plan.place', 'setup.welcome.plan.space', 'setup.welcome.plan.test'] as const;
  return (
    <PageLayout
      ctl={ctl}
      title={t('setup.page.welcome.title')}
      lead={t('setup.welcome.lead')}
      footer={{ main: { label: t('setup.welcome.start'), onClick: ctl.next } }}
      later={[
        { text: t('setup.notes.later.app') },
        { text: t('setup.notes.later.projects') },
        { text: t('setup.notes.later.engine') },
        { text: t('setup.notes.later.space'), detail: view.instance_dir },
      ]}
    >
      <h2>{t('setup.welcome.plan.title')}</h2>
      <ol className="setup-plan">
        {plan.map((key) => (
          <li key={key}>{t(key)}</li>
        ))}
      </ol>
      <h2>{t('setup.welcome.admin.title')}</h2>
      <p>{t('setup.welcome.admin.body')}</p>
      <h2>{t('setup.welcome.release.title')}</h2>
      <p>{t('setup.welcome.release.version', { version: release?.version ?? view.version })}</p>
      {release !== undefined && (
        <p>
          {t('setup.welcome.release.digest')} <code className="setup-digest">{release.engine_digest}</code>
        </p>
      )}
      <p className="setup-hint">{t('setup.welcome.record')}</p>
    </PageLayout>
  );
}
