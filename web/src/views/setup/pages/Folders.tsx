// Where things go (spec 10 section 3.0, drawing W-Setup). Every box is filled in, so pressing the committing
// button without reading is a correct install. A folder can be typed or chosen from the list in the page.
import { useEffect, useState } from 'react';
import { Button } from '../../../ui/index.ts';
import { useWords } from '../../../words/index.ts';
import type { WordKey } from '../../../words/index.ts';
import type { Controller } from '../controller.ts';
import { useDraft } from '../drafts.ts';
import { FolderChooser } from '../FolderChooser.tsx';
import { folderTextProblem, installTarget, sameFolder, trimFolder } from '../folderCheck.ts';
import type { FolderProblem } from '../folderCheck.ts';
import { CheckList, PathField } from '../Parts.tsx';
import { PageLayout } from '../PageLayout.tsx';
import type { LiveItem } from '../PageLayout.tsx';
import type { Answers } from '../types.ts';

interface FolderDraft {
  install: string;
  projects: string;
  repositories: string[];
}

const PROBLEM_WORD: Record<FolderProblem, WordKey> = {
  empty: 'setup.folders.problem.empty',
  too_long: 'setup.folders.problem.too_long',
  network: 'setup.folders.problem.network',
  relative: 'setup.folders.problem.relative',
  parent: 'setup.folders.problem.parent',
};

interface Choosing {
  title: WordKey;
  start: string;
  apply: (path: string) => void;
}

export function FoldersPage({ ctl }: { ctl: Controller }): React.JSX.Element {
  const { t, tk } = useWords();
  const view = ctl.view;
  const os = view.os;
  const answers = view.state.answers;
  const [draft, setDraft] = useDraft<FolderDraft>(ctl, 'folders', () => ({
    install: answers.folders.install === '' ? view.default_install : answers.folders.install,
    projects: answers.folders.projects === '' ? view.default_projects : answers.folders.projects,
    repositories: answers.folders.repositories.slice(),
  }));
  const [choosing, setChoosing] = useState<Choosing | null>(null);

  const collect = (d: FolderDraft): Answers => ({
    ...answers,
    folders: {
      install: view.installed ? answers.folders.install : sameFolder(d.install, view.default_install, os) ? '' : trimFolder(d.install, os),
      projects: sameFolder(d.projects, view.default_projects, os) ? '' : trimFolder(d.projects, os),
      repositories: d.repositories.map((r) => r.trim()).filter((r) => r !== ''),
    },
  });

  // Closing for now keeps what was typed, if the server accepts it.
  const { keepSaver } = ctl;
  useEffect(() => {
    keepSaver(() => ctl.save(collect(draft)));
    return () => {
      keepSaver(null);
    };
  });

  const problemOf = (text: string): string | null => {
    const p = folderTextProblem(text, os);
    return p === null ? null : tk(PROBLEM_WORD[p]);
  };

  const live: LiveItem[] = [];
  if (!view.installed) {
    const p = problemOf(draft.install);
    live.push(p === null ? { ok: true, text: t('setup.folders.live.app_ok', { path: installTarget(draft.install, os) }) } : { ok: false, text: t('setup.folders.live.app_bad', { problem: p }) });
  }
  {
    const p = problemOf(draft.projects);
    live.push(p === null ? { ok: true, text: t('setup.folders.live.projects_ok', { path: trimFolder(draft.projects, os) }) } : { ok: false, text: t('setup.folders.live.projects_bad', { problem: p }) });
  }
  draft.repositories.forEach((r, i) => {
    if (r.trim() === '') return;
    const p = problemOf(r);
    live.push(p === null ? { ok: true, text: t('setup.folders.live.existing_ok', { path: r.trim() }) } : { ok: false, text: t('setup.folders.live.existing_bad', { n: i + 1, problem: p }) });
  });
  const record = ctl.step('folders');
  for (const c of record.checks) live.push({ ok: c.verdict === 'pass' || c.verdict === 'info', text: `${c.title}. ${c.detail}` });

  const check = (d: FolderDraft, then: 'preflight'): void => {
    ctl.work('setup.busy.checking_folders', async () => {
      await ctl.save(collect(d));
      return (await ctl.runSteps(['folders'])) ? then : undefined;
    });
  };

  const keepAll = (): void => {
    const d: FolderDraft = { install: view.default_install, projects: view.default_projects, repositories: [] };
    setDraft(d);
    ctl.work('setup.busy.checking_folders', async () => {
      await ctl.save(collect(d));
      if (!(await ctl.runSteps(['folders']))) return undefined;
      // Keeping every suggestion also runs the checks, which only look, so the next page can be Install.
      return (await ctl.runSteps(['preflight'])) ? 'dependencies' : 'preflight';
    });
  };

  const setRepo = (index: number, value: string): void => {
    setDraft({ ...draft, repositories: draft.repositories.map((r, i) => (i === index ? value : r)) });
  };

  return (
    <PageLayout
      ctl={ctl}
      title={t('setup.folders.title')}
      lead={t('setup.folders.intro')}
      footer={{ main: { label: t('setup.folders.check'), onClick: () => { check(draft, 'preflight'); } }, second: { label: t('setup.folders.keep_all'), onClick: keepAll } }}
      live={live}
      later={[
        ...(view.installed ? [] : [{ text: t('setup.notes.later.app'), detail: installTarget(draft.install, os) }]),
        { text: t('setup.notes.later.projects'), detail: trimFolder(draft.projects, os) },
        ...(os === 'windows' ? [{ text: t('setup.notes.later.shortcut') }] : []),
      ]}
    >
      {view.installed ? (
        <div className="setup-path">
          <p className="ui-field__label">{t('setup.folders.app.label')}</p>
          <p>
            {t('setup.folders.app.installed')} <code>{view.install_dir}</code>
          </p>
          <p className="ui-field__help">{t('setup.folders.app.fixed')}</p>
        </div>
      ) : (
        <PathField
          label={t('setup.folders.app.label')}
          value={draft.install}
          onChange={(install) => {
            setDraft({ ...draft, install });
          }}
          help={t('setup.folders.app.help')}
          error={problemOf(draft.install)}
          action={{
            label: t('setup.folders.choose'),
            onClick: () => {
              setChoosing({ title: 'setup.folders.choose_app', start: draft.install, apply: (install) => { setDraft({ ...draft, install }); } });
            },
          }}
        />
      )}
      <PathField
        label={t('setup.folders.projects.label')}
        value={draft.projects}
        onChange={(projects) => {
          setDraft({ ...draft, projects });
        }}
        help={t('setup.folders.projects.help')}
        error={problemOf(draft.projects)}
        action={{
          label: t('setup.folders.choose'),
          onClick: () => {
            setChoosing({ title: 'setup.folders.choose_projects', start: draft.projects, apply: (projects) => { setDraft({ ...draft, projects }); } });
          },
        }}
      />
      <div role="group" aria-labelledby="setup-existing" className="setup-existing">
        <h2 id="setup-existing" className="ui-field__label">
          {t('setup.folders.existing.label')}
        </h2>
        {draft.repositories.map((repo, index) => (
          <PathField
            key={index}
            label={t('setup.folders.existing.n', { n: index + 1 })}
            value={repo}
            onChange={(value) => {
              setRepo(index, value);
            }}
            error={repo.trim() === '' ? null : problemOf(repo)}
            action={{
              label: t('setup.folders.choose'),
              onClick: () => {
                setChoosing({ title: 'setup.folders.choose_existing', start: repo, apply: (path) => { setRepo(index, path); } });
              },
            }}
            extra={{
              label: t('setup.folders.remove_short'),
              ariaLabel: t('setup.folders.remove', { name: repo === '' ? String(index + 1) : repo }),
              onClick: () => {
                setDraft({ ...draft, repositories: draft.repositories.filter((_, i) => i !== index) });
              },
            }}
          />
        ))}
        <p className="ui-field__help">{t('setup.folders.existing.help')}</p>
        <Button
          variant="second"
          onClick={() => {
            setChoosing({
              title: 'setup.folders.choose_existing',
              start: draft.repositories[draft.repositories.length - 1] ?? draft.projects,
              apply: (path) => {
                if (!draft.repositories.includes(path)) setDraft({ ...draft, repositories: [...draft.repositories, path] });
              },
            });
          }}
        >
          {draft.repositories.length === 0 ? t('setup.folders.add_first') : t('setup.folders.add_another')}
        </Button>
      </div>
      {record.status !== 'pending' && record.checks.length > 0 && (
        <>
          <h2>{t('setup.folders.result')}</h2>
          <CheckList label={t('setup.folders.result')} checks={record.checks} />
        </>
      )}
      {choosing !== null && (
        <FolderChooser
          client={ctl.client}
          os={os}
          title={tk(choosing.title)}
          start={choosing.start}
          onUse={(path) => {
            choosing.apply(path);
            setChoosing(null);
          }}
          onCancel={() => {
            setChoosing(null);
          }}
        />
      )}
    </PageLayout>
  );
}
