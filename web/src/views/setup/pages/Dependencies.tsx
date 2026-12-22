// What mandalia needs on this computer (spec 10 section 3.2): found, missing or waiting for a restart, the exact
// actions setup will take, the licence, live output while it runs, and the offer to restart.
import { useRef, useState } from 'react';
import { Button, Choice, Meter } from '../../../ui/index.ts';
import { useWords } from '../../../words/index.ts';
import type { Controller } from '../controller.ts';
import { safeWebAddress } from '../folderCheck.ts';
import { pageState } from '../model.ts';
import { CheckList, ProgressLog, Tick } from '../Parts.tsx';
import { PageLayout } from '../PageLayout.tsx';
import { problemFromJob } from '../problems.ts';
import type { Action, DepReport, EngineState } from '../types.ts';

function needsAdministrator(plan: readonly Action[]): boolean {
  return plan.some((a) => a.type === 'enable_os_feature' || a.type === 'run_installer');
}

const STATE_WORD = {
  running: 'setup.dep.state.running',
  stopped: 'setup.dep.state.stopped',
  missing: 'setup.dep.state.missing',
  restart_needed: 'setup.dep.state.restart_needed',
} as const satisfies Record<EngineState, string>;

function Restart({ ctl }: { ctl: Controller }): React.JSX.Element {
  const { t } = useWords();
  return (
    <section className="setup-restart" aria-labelledby="setup-restart-title">
      <h2 id="setup-restart-title">{t('setup.restart.title')}</h2>
      <p>{t('setup.restart.body')}</p>
      <Choice
        label={t('setup.restart.title')}
        options={[
          { id: 'now', label: t('setup.restart.now'), effect: t('setup.restart.now.effect'), recommended: true },
          { id: 'later', label: t('setup.restart.later'), effect: t('setup.restart.later.effect') },
        ]}
        onPick={(id) => {
          if (id === 'now') ctl.restartNow();
          else ctl.closeLater();
        }}
      />
    </section>
  );
}

export function DependenciesPage({ ctl }: { ctl: Controller }): React.JSX.Element {
  const { t, tk } = useWords();
  const view = ctl.view;
  const dep: DepReport | null = view.state.dependency;
  const done = pageState(view, ctl.page) === 'done';
  const [accepted, setAccepted] = useState(false);
  const acceptRef = useRef<HTMLDivElement>(null);
  const record = ctl.step('dependencies');
  const restart = dep?.state === 'restart_needed' || view.state.resume_pending;
  const hasPlan = dep !== null && dep.plan.length > 0 && !done && !restart;
  const stopped = dep?.state === 'stopped';

  const check = (): void => {
    ctl.work('setup.busy.checking', async () => {
      await ctl.runSteps(['dependencies']);
      return undefined;
    });
  };

  const install = (): void => {
    if (dep === null) return;
    if (dep.needs_terms && !accepted) {
      ctl.setProblem({ happened: t('setup.dep.terms.happened'), means: t('setup.dep.terms.means', { name: dep.name }) });
      acceptRef.current?.querySelector('input')?.focus();
      return;
    }
    ctl.work('setup.busy.installing', async () => {
      await ctl.client.install(dep.needs_terms && accepted);
      const after = await ctl.waitForJob();
      if (after !== null && after.job.error !== '') ctl.setProblem(problemFromJob(after.job, install));
      return undefined;
    });
  };

  let main: { label: string; onClick: () => void };
  if (done) main = { label: t('setup.dep.next'), onClick: ctl.next };
  else if (hasPlan) main = { label: stopped ? t('setup.dep.start', { name: dep.name }) : t('setup.dep.install', { name: dep.name }), onClick: install };
  else main = { label: t('setup.check_again'), onClick: check };

  const progress = view.job.progress;
  return (
    <PageLayout
      ctl={ctl}
      title={t('setup.page.dependencies.title')}
      lead={t('setup.dep.lead')}
      footer={{ main }}
      quietChecks={hasPlan || restart}
      later={dep === null || done ? [] : dep.plan_text.map((text) => ({ text }))}
    >
      {dep !== null && <p className="setup-dep__state">{tk(STATE_WORD[dep.state], { name: dep.name, version: dep.version })}</p>}
      {record.checks.length > 0 && <CheckList label={t('setup.page.dependencies.title')} checks={record.checks} />}
      {restart && <Restart ctl={ctl} />}
      {hasPlan && (
        <section aria-labelledby="setup-plan-title">
          <h2 id="setup-plan-title">{stopped ? t('setup.dep.start', { name: dep.name }) : t('setup.dep.install', { name: dep.name })}</h2>
          <p>{t('setup.dep.plan.lead')}</p>
          <ol className="setup-plan">
            {dep.plan_text.map((text) => (
              <li key={text}>{text}</li>
            ))}
          </ol>
          {needsAdministrator(dep.plan) && <p className="setup-hint">{t('setup.dep.admin')}</p>}
          {dep.needs_terms && (
            <div ref={acceptRef}>
              <p>
                {dep.licence_note}{' '}
                {safeWebAddress(dep.licence_url) !== null && (
                  <a href={safeWebAddress(dep.licence_url) ?? undefined} target="_blank" rel="noopener noreferrer">
                    {t('setup.dep.licence.read', { name: dep.name })}
                  </a>
                )}
              </p>
              <Tick label={t('setup.dep.licence.accept', { name: dep.name })} checked={accepted} onChange={setAccepted} />
            </div>
          )}
          <p className="setup-hint">
            {t('setup.dep.yourself', { name: dep.name })}{' '}
            <Button variant="text" onClick={check}>
              {t('setup.check_again')}
            </Button>
          </p>
        </section>
      )}
      {progress !== undefined && progress !== null && <Meter label={progress.label} percent={progress.total === 0 ? null : (progress.done / progress.total) * 100} />}
      <ProgressLog job={view.job} label={t('setup.log.label')} />
    </PageLayout>
  );
}
