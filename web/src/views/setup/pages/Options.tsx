// Options (spec 10 section 3.6) and the optional first project (section 3.8).
import { useEffect } from 'react';
import { Field } from '../../../ui/index.ts';
import { useWords } from '../../../words/index.ts';
import type { Controller } from '../controller.ts';
import { useDraft } from '../drafts.ts';
import { wholeNumberIn } from '../folderCheck.ts';
import { PageLayout } from '../PageLayout.tsx';
import type { Answers } from '../types.ts';

export function OptionsPage({ ctl }: { ctl: Controller }): React.JSX.Element {
  const { t } = useWords();
  const answers = ctl.view.state.answers;
  const [draft, setDraft] = useDraft(ctl, 'options', () => ({ capacity: String(answers.runner.capacity), brand: answers.look.brand }));
  const collect = (d: { capacity: string; brand: string }): Answers => ({
    ...answers,
    runner: { capacity: Number(d.capacity) },
    look: { ...answers.look, brand: d.brand.trim() },
  });
  const { keepSaver } = ctl;
  useEffect(() => {
    keepSaver(() => ctl.save(collect(draft)));
    return () => {
      keepSaver(null);
    };
  });
  const capacityBad = !wholeNumberIn(draft.capacity, 1, 64);
  const commit = (): void => {
    if (capacityBad) {
      document.querySelector<HTMLInputElement>('[aria-invalid="true"]')?.focus();
      return;
    }
    ctl.work('setup.busy.saving', async () => {
      await ctl.save(collect(draft));
      return (await ctl.runSteps(ctl.page.steps)) ? 'project' : undefined;
    });
  };
  return (
    <PageLayout ctl={ctl} title={t('setup.page.options.title')} lead={t('setup.options.lead')} footer={{ main: { label: t('setup.save_continue'), onClick: commit } }}>
      <Field label={t('setup.options.capacity.label')} help={t('setup.options.capacity.help')} error={capacityBad ? t('setup.options.capacity.bad') : undefined} type="number" min={1} max={64} value={draft.capacity} onChange={(e) => { setDraft({ ...draft, capacity: e.target.value }); }} />
      <Field label={t('setup.options.brand.label')} help={t('setup.options.brand.help')} maxLength={40} value={draft.brand} autoComplete="off" onChange={(e) => { setDraft({ ...draft, brand: e.target.value }); }} />
    </PageLayout>
  );
}

export function ProjectPage({ ctl }: { ctl: Controller }): React.JSX.Element {
  const { t } = useWords();
  const answers = ctl.view.state.answers;
  const [url, setUrl] = useDraft(ctl, 'project', () => answers.project.url);
  const collect = (u: string): Answers => ({ ...answers, project: { url: u.trim() } });
  const { keepSaver } = ctl;
  useEffect(() => {
    keepSaver(() => ctl.save(collect(url)));
    return () => {
      keepSaver(null);
    };
  });
  const commit = (): void => {
    ctl.work('setup.busy.saving', async () => {
      await ctl.save(collect(url));
      return (await ctl.runSteps(ctl.page.steps)) ? 'finish' : undefined;
    });
  };
  return (
    <PageLayout
      ctl={ctl}
      title={t('setup.page.project.title')}
      lead={t('setup.project.lead')}
      footer={{ main: { label: url.trim() === '' ? t('setup.project.without') : t('setup.project.add'), onClick: commit } }}
    >
      <Field label={t('setup.project.url.label')} help={t('setup.project.url.help')} placeholder={t('setup.project.url.placeholder')} value={url} autoComplete="off" spellCheck={false} mono onChange={(e) => { setUrl(e.target.value); }} />
    </PageLayout>
  );
}
