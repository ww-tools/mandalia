// Name, port, start at login, and the folders chosen earlier, named before anything is made (spec 10 section 3.3).
// This step installs mandalia; live output follows it.
import { useEffect } from 'react';
import { Field, Meter } from '../../../ui/index.ts';
import { useWords } from '../../../words/index.ts';
import type { Controller } from '../controller.ts';
import { useDraft } from '../drafts.ts';
import { wholeNumberIn } from '../folderCheck.ts';
import { pageState } from '../model.ts';
import { CheckList, ProgressLog, Tick } from '../Parts.tsx';
import { PageLayout } from '../PageLayout.tsx';
import type { Answers } from '../types.ts';

interface InstanceDraft {
  name: string;
  port: string;
  parallel: string;
  login: boolean;
}

export function InstancePage({ ctl }: { ctl: Controller }): React.JSX.Element {
  const { t } = useWords();
  const view = ctl.view;
  const answers = view.state.answers;
  const [draft, setDraft] = useDraft<InstanceDraft>(ctl, 'instance', () => ({
    name: answers.instance.name,
    port: answers.instance.listen.split(':').pop() ?? '',
    parallel: String(answers.instance.parallel_steps),
    login: answers.instance.start_at_login,
  }));
  const done = pageState(view, ctl.page) === 'done';
  const collect = (d: InstanceDraft): Answers => ({
    ...answers,
    instance: { name: d.name.trim(), listen: `127.0.0.1:${d.port.trim()}`, parallel_steps: Number(d.parallel), start_at_login: d.login },
  });
  const changed = JSON.stringify(collect(draft)) !== JSON.stringify(answers);

  const { keepSaver } = ctl;
  useEffect(() => {
    keepSaver(() => ctl.save(collect(draft)));
    return () => {
      keepSaver(null);
    };
  });

  const portBad = !wholeNumberIn(draft.port, 1024, 65535);
  const parallelBad = !wholeNumberIn(draft.parallel, 1, 16);
  const install = (): void => {
    if (portBad || parallelBad) {
      document.querySelector<HTMLInputElement>('[aria-invalid="true"]')?.focus();
      return;
    }
    ctl.work('setup.busy.installing_instance', async () => {
      await ctl.save(collect(draft));
      await ctl.runSteps(['instance']);
      return undefined;
    });
  };

  let label = t('setup.instance.install');
  let onClick = install;
  if (done && !changed) {
    label = t('setup.instance.next');
    onClick = ctl.next;
  } else if (done) {
    label = t('setup.instance.save');
  }

  const set = (patch: Partial<InstanceDraft>): void => {
    setDraft({ ...draft, ...patch });
  };
  const progress = view.job.progress;
  const record = ctl.step('instance');
  return (
    <PageLayout
      ctl={ctl}
      title={t('setup.page.instance.title')}
      lead={t('setup.instance.lead')}
      footer={{ main: { label, onClick } }}
      later={done ? [] : [{ text: t('setup.notes.later.instance'), detail: view.instance_dir }, { text: t('setup.notes.later.settings') }, { text: t('setup.notes.later.running') }]}
    >
      <p>
        {t('setup.instance.places', { app: view.install_dir, projects: view.projects_dir })}
      </p>
      <Field label={t('setup.instance.name.label')} help={t('setup.instance.name.help')} value={draft.name} autoComplete="off" spellCheck={false} onChange={(e) => { set({ name: e.target.value }); }} />
      <Field label={t('setup.instance.port.label')} help={t('setup.instance.port.help')} error={portBad ? t('setup.instance.port.bad') : undefined} type="number" min={1024} max={65535} value={draft.port} onChange={(e) => { set({ port: e.target.value }); }} />
      <Field label={t('setup.instance.parallel.label')} help={t('setup.instance.parallel.help')} error={parallelBad ? t('setup.instance.parallel.bad') : undefined} type="number" min={1} max={16} value={draft.parallel} onChange={(e) => { set({ parallel: e.target.value }); }} />
      <Tick label={t('setup.instance.login')} checked={draft.login} onChange={(login) => { set({ login }); }} />
      {progress !== undefined && progress !== null && <Meter label={progress.label} percent={progress.total === 0 ? null : (progress.done / progress.total) * 100} />}
      <ProgressLog job={view.job} label={t('setup.log.label')} />
      {done && record.checks.length > 0 && (
        <>
          <h2>{t('setup.instance.result')}</h2>
          <CheckList label={t('setup.instance.result')} checks={record.checks} />
        </>
      )}
    </PageLayout>
  );
}
