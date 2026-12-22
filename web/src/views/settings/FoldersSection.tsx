// Folders: where new projects go (a generated field), each project's folder with "stop using" (the folder itself is
// left alone), and where the application is kept.
import { useRef, useState } from 'react';
import { useNavigate } from '../../app/router.tsx';
import { useAction, useResource } from '../../api/hooks.ts';
import type { Project } from '../../api/types.ts';
import { ConfirmDialog, Button, EmptyState, Entry, ErrorState, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { useSettingsForm } from './form.tsx';
import { SectionFields } from './SectionFields.tsx';

export function FoldersSection(): React.JSX.Element {
  const { t, tn } = useWords();
  const navigate = useNavigate();
  const form = useSettingsForm();
  const { resource, reload } = useResource(async (c, signal) => (await c.call('GET /projects', { query: { limit: 500 }, signal })).items, [], { refreshOn: ['project.'] });
  const [stopping, setStopping] = useState<Project | null>(null);
  const stop = useAction((c, id: string) => c.call('DELETE /projects/{id}', { params: { id } }));
  const appFolder = form.savedValueOf('instance.data_dir');

  const tried = useRef('');
  const stopLooking = (id: string): void => {
    if (stop.action.state === 'running') return;
    tried.current = id;
    void stop.run(id).then(reload);
  };
  let list: React.JSX.Element;
  if (resource.state === 'loading') list = <Loading />;
  else if (resource.state === 'error') list = <ErrorState error={resource.error} onRetry={reload} />;
  else if (resource.data.length === 0)
    list = (
      <EmptyState
        sentence={t('settings.folders.empty')}
        action={{
          label: t('settings.folders.add'),
          onClick: () => {
            navigate('/projects/add');
          },
        }}
      />
    );
  else
    list = (
      <RuledList label={t('settings.folders.projects_title')}>
        {resource.data.map((p) => (
          <Entry key={p.id} title={p.name} detail={`${t('settings.folders.in', { folder: p.folder })} ${tn('settings.folders.open', p.counts.requests_open)}`}>
            <div className="set-actions">
              <Button
                variant="text"
                onClick={() => {
                  stop.reset();
                  setStopping(p);
                }}
              >
                {t('settings.folders.stop')}
              </Button>
            </div>
          </Entry>
        ))}
      </RuledList>
    );

  return (
    <>
      <SectionFields section="folders" />
      <section className="set-block" aria-labelledby="set-projects">
        <h3 id="set-projects">{t('settings.folders.projects_title')}</h3>
        {list}
        {stop.action.state === 'failed' && (
          <ErrorState
            error={stop.action.error}
            onRetry={() => {
              stopLooking(tried.current);
            }}
            handlers={{
              dismiss: stop.reset,
              reload: () => {
                stop.reset();
                reload();
              },
            }}
          />
        )}
      </section>
      {typeof appFolder === 'string' && appFolder !== '' && <p className="set-note">{t('settings.folders.app', { path: appFolder })}</p>}
      {stopping !== null && (
        <ConfirmDialog
          title={t('settings.folders.stop_title', { name: stopping.name })}
          lose={t('settings.folders.stop_lose', { name: stopping.name })}
          confirmLabel={t('settings.folders.stop')}
          cancelLabel={t('settings.folders.keep')}
          onCancel={() => {
            setStopping(null);
          }}
          onConfirm={() => {
            const id = stopping.id;
            setStopping(null);
            stopLooking(id);
          }}
        />
      )}
    </>
  );
}
