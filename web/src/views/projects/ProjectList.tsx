// The list of projects: one ruled line each, and one button to add another.
import { useResource } from '../../api/hooks.ts';
import type { Project } from '../../api/types.ts';
import { useNavigate } from '../../app/router.tsx';
import { Button, EmptyState, Entry, ErrorState, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';

function Detail({ project }: { project: Project }): React.JSX.Element {
  const { t, tn } = useWords();
  const open = project.counts.requests_open;
  const checks = project.onboarding !== 'accepted' ? t('projects.list.not_set_up') : project.has_checks ? t('projects.list.checked') : t('projects.list.unchecked');
  return (
    <>
      {open === 0 ? t('projects.list.none_open') : tn('projects.list.open', open)}
      {' · '}
      {checks}
    </>
  );
}

export function ProjectList(): React.JSX.Element {
  const { t } = useWords();
  const navigate = useNavigate();
  const { resource, reload } = useResource(async (c, signal) => (await c.call('GET /projects', { query: { limit: 200 }, signal })).items, [], { refreshOn: ['project.'] });
  const add = (): void => {
    navigate('/projects/add');
  };
  if (resource.state === 'loading') return <Loading />;
  if (resource.state === 'error') return <ErrorState error={resource.error} onRetry={reload} />;
  const items = resource.data;
  return (
    <div className="projects">
      <div className="projects__head">
        <h1>{t('projects.title')}</h1>
        {items.length > 0 && <Button onClick={add}>{t('projects.add')}</Button>}
      </div>
      {items.length === 0 ? (
        <EmptyState sentence={t('projects.list.empty')} action={{ label: t('projects.add'), onClick: add }} />
      ) : (
        <>
          <p className="projects__lead">{t('projects.list.lead')}</p>
          <RuledList label={t('projects.list.label')}>
            {items.map((p) => (
              <Entry
                key={p.id}
                title={p.name}
                detail={<Detail project={p} />}
                onClick={() => {
                  navigate(`/projects/${encodeURIComponent(p.id)}`);
                }}
              />
            ))}
          </RuledList>
        </>
      )}
    </div>
  );
}
