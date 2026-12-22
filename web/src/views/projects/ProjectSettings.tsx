// A project's own Settings: checks, services, schedules and notes for agents. Saving files a request,
// because the saved setup lives in the project and a change to it deserves the same checks as any other.
import { useState } from 'react';
import { useAction, useResource } from '../../api/hooks.ts';
import type { Manifest, Project, ScheduleInfo, ServiceInfo, TicketSummary } from '../../api/types.ts';
import { Link, useNavigate } from '../../app/router.tsx';
import { Button, EmptyState, Entry, ErrorState, Field, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { parseManifest, sameModel, writeManifest } from './manifest.ts';
import type { CheckEntry, ManifestModel } from './manifest.ts';

function serviceWords(service: ServiceInfo, t: ReturnType<typeof useWords>['t']): string {
  if (!service.enabled) return t('projects.set.service.off');
  const s = service.status;
  switch (s.state) {
    case 'running':
      return t('projects.set.service.running');
    case 'starting':
      return t('projects.set.service.starting');
    case 'stopped':
      return t('projects.set.service.stopped');
    case 'failing':
      return t('projects.set.service.failing', { reason: s.reason });
  }
}

function Services({ project }: { project: string }): React.JSX.Element {
  const { t } = useWords();
  const { resource, reload } = useResource(async (c, signal) => (await c.call('GET /services', { query: { limit: 500 }, signal })).items.filter((s: ServiceInfo) => s.project === project), [project]);
  return (
    <section className="projects__section" aria-labelledby="projects-services">
      <h2 id="projects-services">{t('projects.set.services')}</h2>
      <p className="projects__help">{t('projects.set.services.help')}</p>
      {resource.state === 'loading' && <Loading />}
      {resource.state === 'error' && <ErrorState error={resource.error} onRetry={reload} />}
      {resource.state === 'ready' &&
        (resource.data.length === 0 ? (
          <p>{t('projects.set.services.none')}</p>
        ) : (
          <RuledList label={t('projects.set.services')}>
            {resource.data.map((s) => (
              <Entry key={s.id} title={s.name} detail={`${serviceWords(s, t)} · ${s.route}`} />
            ))}
          </RuledList>
        ))}
    </section>
  );
}

function Schedules({ project }: { project: string }): React.JSX.Element {
  const { t } = useWords();
  const { resource, reload } = useResource(async (c, signal) => (await c.call('GET /schedules', { query: { limit: 500 }, signal })).items.filter((s: ScheduleInfo) => s.project === project), [project]);
  return (
    <section className="projects__section" aria-labelledby="projects-schedules">
      <h2 id="projects-schedules">{t('projects.set.schedules')}</h2>
      <p className="projects__help">{t('projects.set.schedules.help')}</p>
      {resource.state === 'loading' && <Loading />}
      {resource.state === 'error' && <ErrorState error={resource.error} onRetry={reload} />}
      {resource.state === 'ready' &&
        (resource.data.length === 0 ? (
          <p>{t('projects.set.schedules.none')}</p>
        ) : (
          <RuledList label={t('projects.set.schedules')}>
            {resource.data.map((s) => (
              <Entry key={s.id} title={s.name} detail={`${s.when} · ${s.enabled ? t('projects.set.schedule.on') : t('projects.set.schedule.off')}`} />
            ))}
          </RuledList>
        ))}
    </section>
  );
}

interface FormProps {
  project: Project;
  manifest: Manifest;
  reloadManifest: () => void;
  onFiled: (ticket: TicketSummary) => void;
}

function SettingsForm({ project, manifest, reloadManifest, onFiled }: FormProps): React.JSX.Element {
  const { t } = useWords();
  const parsed = parseManifest(manifest.text);
  const [model, setModel] = useState<ManifestModel>(parsed.model);
  // what is already filed as a request: saving again without a change would only file the same request twice
  const [base, setBase] = useState<ManifestModel>(parsed.model);
  const [openAt, setOpenAt] = useState<number | null>(null);
  const [tried, setTried] = useState(false);
  const save = useAction((c, text: string) => c.call('POST /projects/{id}/manifest', { params: { id: project.id }, body: { text, version: manifest.version } }));
  const saveRun = save.run;
  const dirty = !sameModel(model, base);
  const incomplete = (c: CheckEntry): boolean => c.name.trim() === '' || c.command.trim() === '';

  const setCheck = (i: number, change: Partial<CheckEntry>): void => {
    setModel((m) => ({ ...m, checks: m.checks.map((c, at) => (at === i ? { ...c, ...change } : c)) }));
  };
  const submit = (): void => {
    setTried(true);
    if (model.checks.some(incomplete)) return;
    const next: ManifestModel = { ...model, checks: model.checks.map((c) => ({ ...c, name: c.name.trim(), command: c.command.trim() })) };
    void saveRun(writeManifest(parsed.rest, next)).then((ticket) => {
      if (ticket !== null) {
        setBase(next);
        onFiled(ticket);
      }
    });
  };

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <section className="projects__section" aria-labelledby="projects-checks">
        <h2 id="projects-checks">{t('projects.set.checks')}</h2>
        <p className="projects__help">{t('projects.set.checks.help')}</p>
        {model.checks.length === 0 && <p>{t('projects.set.checks.none')}</p>}
        <ul className="ui-ruled">
          {model.checks.map((c, i) => (
            <li key={i} className="projects__check">
              <label className="projects__use">
                <input
                  type="checkbox"
                  checked={c.enabled}
                  onChange={(e) => {
                    setCheck(i, { enabled: e.target.checked });
                  }}
                />
                {t('projects.set.check.use', { name: c.name === '' ? t('projects.set.check.new') : c.name })}
              </label>
              <details
                open={openAt === i}
                onToggle={(e) => {
                  const isOpen = e.currentTarget.open;
                  setOpenAt((at) => (isOpen ? i : at === i ? null : at));
                }}
              >
                <summary>{t('projects.set.check.details')}</summary>
                <Field
                  label={t('projects.set.check.name')}
                  value={c.name}
                  autoComplete="off"
                  {...(tried && c.name.trim() === '' ? { error: t('projects.set.check.needed') } : {})}
                  onChange={(e) => {
                    setCheck(i, { name: e.target.value });
                  }}
                />
                <Field
                  label={t('projects.set.check.command')}
                  value={c.command}
                  mono
                  autoComplete="off"
                  spellCheck={false}
                  {...(tried && c.command.trim() === '' ? { error: t('projects.set.check.needed') } : {})}
                  onChange={(e) => {
                    setCheck(i, { command: e.target.value });
                  }}
                />
                <Button
                  variant="text"
                  onClick={() => {
                    setModel((m) => ({ ...m, checks: m.checks.filter((_, at) => at !== i) }));
                    setOpenAt(null);
                  }}
                >
                  {t('projects.set.check.remove', { name: c.name === '' ? t('projects.set.check.new') : c.name })}
                </Button>
              </details>
            </li>
          ))}
        </ul>
        <div className="projects__actions">
          <Button
            variant="second"
            onClick={() => {
              setModel((m) => ({ ...m, checks: [...m.checks, { name: '', command: '', enabled: true, extra: '' }] }));
              setOpenAt(model.checks.length);
            }}
          >
            {t('projects.set.check.add')}
          </Button>
        </div>
      </section>

      <Services project={project.id} />
      <Schedules project={project.id} />

      <section className="projects__section" aria-labelledby="projects-notes">
        <h2 id="projects-notes">{t('projects.set.notes')}</h2>
        <Field
          multiline
          label={t('projects.set.notes.label')}
          help={t('projects.set.notes.help')}
          value={model.notes}
          rows={6}
          onChange={(e) => {
            setModel((m) => ({ ...m, notes: e.target.value }));
          }}
        />
      </section>

      <section className="projects__section">
        <p className="projects__help">{t('projects.set.lead')}</p>
        {save.action.state === 'failed' && <ErrorState error={save.action.error} onRetry={submit} handlers={{ reload: reloadManifest }} />}
        <div className="projects__actions">
          <Button type="submit" disabled={!dirty || save.action.state === 'running'}>
            {t('projects.set.save')}
          </Button>
        </div>
        {!dirty && <p className="projects__status">{t('projects.set.unchanged')}</p>}
      </section>
    </form>
  );
}

export function ProjectSettings({ project }: { project: Project }): React.JSX.Element {
  const { t } = useWords();
  const navigate = useNavigate();
  const [filed, setFiled] = useState<TicketSummary | null>(null);
  const { resource, reload } = useResource((c, signal) => c.call('GET /projects/{id}/manifest', { params: { id: project.id }, signal }), [project.id]);
  if (resource.state === 'loading') return <Loading />;
  if (resource.state === 'error') {
    if (resource.error.status === 404) {
      return (
        <EmptyState
          sentence={t('projects.page.not_set_up')}
          action={{
            label: t('projects.page.set_up'),
            onClick: () => {
              navigate(`/projects/add?project=${encodeURIComponent(project.id)}`);
            },
          }}
        />
      );
    }
    return <ErrorState error={resource.error} onRetry={reload} />;
  }
  return (
    <div>
      <h2 className="projects__section">{t('projects.set.title')}</h2>
      {filed !== null && (
        <p className="projects__notice" role="status">
          {t('projects.set.filed', { title: filed.title })}{' '}
          <Link to={`/requests/${encodeURIComponent(filed.id)}`} className="projects__link">
            {t('projects.set.see')}
          </Link>
        </p>
      )}
      <SettingsForm
        key={resource.data.version}
        project={project}
        manifest={resource.data}
        reloadManifest={reload}
        onFiled={(ticket) => {
          setFiled(ticket);
          reload();
        }}
      />
    </div>
  );
}
