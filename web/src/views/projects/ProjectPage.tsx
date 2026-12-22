// One project: where it lives, its Settings, and stopping its use (the folder itself is left alone).
import { ExtensionSlot } from '../../extensions/ExtensionSlot.tsx';
import { useState } from 'react';
import { useAction, useResource } from '../../api/hooks.ts';
import { Link, useNavigate, useParams } from '../../app/router.tsx';
import { useShell } from '../../app/shell.tsx';
import { Button, ConfirmDialog, ErrorState, Loading } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { ProjectSettings } from './ProjectSettings.tsx';

export function ProjectPage(): React.JSX.Element {
  const { t } = useWords();
  const navigate = useNavigate();
  const { reloadProjects } = useShell();
  const id = useParams()['id'] ?? '';
  const { resource, reload } = useResource((c, signal) => c.call('GET /projects/{id}', { params: { id }, signal }), [id], { refreshOn: ['project.'] });
  const [asking, setAsking] = useState(false);
  const stop = useAction((c) => c.call('DELETE /projects/{id}', { params: { id } }));
  const stopRun = stop.run;
  if (resource.state === 'loading') return <Loading />;
  if (resource.state === 'error') {
    return (
      <ErrorState
        error={resource.error}
        onRetry={reload}
        handlers={{
          go_home: () => {
            navigate('/projects');
          },
        }}
      />
    );
  }
  const project = resource.data;
  const confirm = (): void => {
    setAsking(false);
    void stopRun().then((done) => {
      if (done !== null) {
        reloadProjects();
        navigate('/projects');
      }
    });
  };
  return (
    <div className="projects">
      <div className="projects__back">
        <Link to="/projects" className="projects__link">
          {t('projects.page.back')}
        </Link>
      </div>
      <div className="projects__head">
        <h1>{project.name}</h1>
        <Button
          variant="second"
          onClick={() => {
            stop.reset();
            setAsking(true);
          }}
        >
          {t('projects.page.stop')}
        </Button>
      </div>
      <p className="projects__lead">{t('projects.page.folder', { folder: project.folder })}</p>
      {stop.action.state === 'failed' &&
        // The one refusal a person can do something about: there is still work on it.
        (stop.action.error.code === 'conflict' ? <p role="alert">{t('projects.page.stop_open')}</p> : <ErrorState error={stop.action.error} onRetry={confirm} />)}
      {asking && (
        <ConfirmDialog
          title={t('projects.stop.title', { name: project.name })}
          lose={t('projects.stop.lose', { folder: project.folder })}
          confirmLabel={t('projects.stop.confirm')}
          cancelLabel={t('projects.stop.keep')}
          onConfirm={confirm}
          onCancel={() => {
            setAsking(false);
          }}
        />
      )}
      <ProjectSettings project={project} />
      <ExtensionSlot slot="project.panel" attributes={{ 'project-id': project.id }} headings />
    </div>
  );
}
