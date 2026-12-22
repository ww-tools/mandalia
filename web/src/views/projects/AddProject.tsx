// Add a project (spec 11-app 4.2): four ways in, the folder a new project gets, then the setup proposal.
import { useEffect, useRef, useState } from 'react';
import { useAction, useResource } from '../../api/hooks.ts';
import type { Project, ProjectSource, TicketSummary } from '../../api/types.ts';
import { Link, useNavigate, useQuery } from '../../app/router.tsx';
import { useShell } from '../../app/shell.tsx';
import { Button, EmptyState, Entry, ErrorState, Field, FolderList, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import type { WordKey } from '../../words/index.ts';
import { STARTERS } from './starters.ts';
import type { Starter } from './starters.ts';
import { Proposal } from './Proposal.tsx';

type Way = 'folder' | 'host' | 'address' | 'starter';

const WAYS: readonly { id: Way; label: WordKey }[] = [
  { id: 'folder', label: 'projects.way.folder' },
  { id: 'host', label: 'projects.way.host' },
  { id: 'address', label: 'projects.way.address' },
  { id: 'starter', label: 'projects.way.starter' },
];

const STARTER_LABEL: Record<Starter, WordKey> = {
  website: 'projects.add.starter.website',
  documentation: 'projects.add.starter.documentation',
  notes: 'projects.add.starter.notes',
};

/** The name the kernel will give a project made from an address or a repository. */
function nameFromAddress(text: string): string {
  const last = text.split(/[/\\]/).filter(Boolean).pop() ?? '';
  return last.replace(/\.git$/, '');
}

/** The folder a new project gets: its name inside the projects folder chosen at setup (A18). */
function useWhere(): (name: string) => string {
  const { t } = useWords();
  const { resource } = useResource((c, signal) => c.call('GET /config', { signal }), []);
  const home = resource.state === 'ready' ? resource.data.values['projects.home'] : undefined;
  return (name) => {
    if (typeof home !== 'string' || home === '' || name === '') return t('projects.add.where_unknown');
    const sep = home.includes('\\') ? '\\' : '/';
    return t('projects.add.where', { folder: `${home.replace(/[\\/]$/, '')}${sep}${name}` });
  };
}

interface CreateFormProps {
  onCreate: (source: ProjectSource, name?: string) => void;
}

function FolderWay({ onCreate }: CreateFormProps): React.JSX.Element {
  const { t } = useWords();
  return (
    <div>
      <p className="projects__lead">{t('projects.add.folder.lead')}</p>
      <FolderList
        onUse={(path) => {
          onCreate({ kind: 'folder', path });
        }}
      />
      <p className="projects__where">{t('projects.add.folder.note')}</p>
    </div>
  );
}

function HostWay({ onCreate, onFolder }: CreateFormProps & { onFolder: () => void }): React.JSX.Element {
  const { t } = useWords();
  const navigate = useNavigate();
  const [picked, setPicked] = useState<string | null>(null);
  const where = useWhere();
  const setup = useResource((c, signal) => c.call('GET /setup', { signal }), []);
  const connected = setup.resource.state === 'ready' && setup.resource.data.steps.some((s) => s.id === 'forge' && s.status.state === 'done');
  const repos = useResource(async (c, signal) => (await c.call('GET /code-host/repos', { signal })).items, [], { enabled: connected });
  if (setup.resource.state === 'loading') return <Loading />;
  if (setup.resource.state === 'error') return <ErrorState error={setup.resource.error} onRetry={setup.reload} />;
  if (!connected) {
    return (
      <EmptyState
        sentence={t('projects.add.host.none')}
        action={{
          label: t('projects.add.host.connect'),
          onClick: () => {
            navigate('/settings/code_host');
          },
        }}
      >
        <Button variant="text" onClick={onFolder}>
          {t('projects.add.host.folder')}
        </Button>
      </EmptyState>
    );
  }
  if (repos.resource.state === 'loading') return <Loading />;
  if (repos.resource.state === 'error') return <ErrorState error={repos.resource.error} onRetry={repos.reload} />;
  const items = repos.resource.data;
  if (items.length === 0) {
    return <EmptyState sentence={t('projects.add.host.empty')} action={{ label: t('projects.add.host.folder'), onClick: onFolder }} />;
  }
  return (
    <div>
      <p className="projects__lead">{t('projects.add.host.lead')}</p>
      <RuledList label={t('projects.add.host.list')}>
        {items.map((r) => (
          <Entry
            key={r.name}
            title={r.name}
            detail={r.description ?? undefined}
            selected={picked === r.name}
            onClick={() => {
              setPicked(r.name);
            }}
          />
        ))}
      </RuledList>
      {picked !== null && (
        <>
          <p className="projects__where">{where(nameFromAddress(picked))}</p>
          <Button
            onClick={() => {
              onCreate({ kind: 'host_repo', repo: picked });
            }}
          >
            {t('projects.add.address.button')}
          </Button>
        </>
      )}
    </div>
  );
}

function AddressWay({ onCreate }: CreateFormProps): React.JSX.Element {
  const { t } = useWords();
  const [url, setUrl] = useState('');
  const [needed, setNeeded] = useState(false);
  const where = useWhere();
  const submit = (): void => {
    if (url.trim() === '') {
      setNeeded(true);
      return;
    }
    onCreate({ kind: 'address', url: url.trim() });
  };
  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <Field
        label={t('projects.add.address.label')}
        help={t('projects.add.address.help')}
        value={url}
        autoComplete="off"
        spellCheck={false}
        {...(needed && url.trim() === '' ? { error: t('projects.add.address.needed') } : {})}
        onChange={(e) => {
          setUrl(e.target.value);
        }}
      />
      {url.trim() !== '' && <p className="projects__where">{where(nameFromAddress(url.trim()))}</p>}
      <Button type="submit">{t('projects.add.address.button')}</Button>
    </form>
  );
}

function StarterWay({ onCreate }: CreateFormProps): React.JSX.Element {
  const { t, tk } = useWords();
  const [starter, setStarter] = useState<Starter | null>(null);
  const [name, setName] = useState('');
  const [needed, setNeeded] = useState(false);
  const where = useWhere();
  const pick = (s: Starter): void => {
    setStarter(s);
    setName(`my-${s}`);
  };
  return (
    <div>
      <p className="projects__lead">{t('projects.add.starter.lead')}</p>
      <RuledList label={t('projects.add.starter.label')}>
        {STARTERS.map((s) => (
          <Entry
            key={s}
            title={tk(STARTER_LABEL[s])}
            selected={starter === s}
            onClick={() => {
              pick(s);
            }}
          />
        ))}
      </RuledList>
      {starter !== null && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (name.trim() === '') {
              setNeeded(true);
              return;
            }
            onCreate({ kind: 'starter', starter }, name.trim());
          }}
        >
          <Field
            label={t('projects.add.starter.name')}
            value={name}
            autoComplete="off"
            spellCheck={false}
            {...(needed && name.trim() === '' ? { error: t('projects.add.starter.name_needed') } : {})}
            onChange={(e) => {
              setName(e.target.value);
            }}
          />
          <p className="projects__where">{where(name.trim())}</p>
          <Button type="submit">{t('projects.add.starter.button')}</Button>
        </form>
      )}
    </div>
  );
}

/** The wizard from the first choice to the project being added. */
function Wizard({ onAdded }: { onAdded: (project: Project) => void }): React.JSX.Element {
  const { t, tk } = useWords();
  const { reloadProjects } = useShell();
  const [way, setWay] = useState<Way | null>(null);
  const [last, setLast] = useState<{ source: ProjectSource; name?: string } | null>(null);
  const create = useAction((c, body: { source: ProjectSource; name?: string }) => c.call('POST /projects', { body }));
  const createRun = create.run;
  const submit = (source: ProjectSource, name?: string): void => {
    if (create.action.state === 'running') return; // one press adds one project
    const body = name === undefined ? { source } : { source, name };
    setLast(body);
    void createRun(body).then((p) => {
      if (p !== null) {
        reloadProjects();
        onAdded(p);
      }
    });
  };
  const back = (): void => {
    create.reset();
    setWay(null);
  };
  return (
    <div className="projects">
      <h1>{t('projects.add')}</h1>
      {create.action.state === 'running' && (
        <p className="projects__status" role="status">
          {t('projects.add.working')}
        </p>
      )}
      {create.action.state === 'failed' && (
        <ErrorState
          error={create.action.error}
          onRetry={() => {
            if (last !== null) submit(last.source, last.name);
          }}
          handlers={{ dismiss: create.reset }}
        />
      )}
      {way === null ? (
        <>
          <p className="projects__lead">{t('projects.add.lead')}</p>
          <div className="projects__stack" role="group" aria-label={t('projects.add.ways')}>
            {WAYS.map((w) => (
              <Button
                key={w.id}
                variant="second"
                block
                onClick={() => {
                  create.reset();
                  setWay(w.id);
                }}
              >
                {tk(w.label)}
              </Button>
            ))}
          </div>
        </>
      ) : (
        <>
          <div className="projects__back">
            <Button variant="text" onClick={back}>
              {t('projects.add.back')}
            </Button>
          </div>
          {way === 'folder' && <FolderWay onCreate={submit} />}
          {way === 'host' && (
            <HostWay
              onCreate={submit}
              onFolder={() => {
                setWay('folder');
              }}
            />
          )}
          {way === 'address' && <AddressWay onCreate={submit} />}
          {way === 'starter' && <StarterWay onCreate={submit} />}
        </>
      )}
    </div>
  );
}

/** Opens a project that was added but not set up, straight at its proposal. */
function Resume({ id, onAccepted, onLater }: { id: string; onAccepted: (ticket: TicketSummary) => void; onLater: () => void }): React.JSX.Element {
  const { resource, reload } = useResource((c, signal) => c.call('GET /projects/{id}', { params: { id }, signal }), [id]);
  const navigate = useNavigate();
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
  return <Proposal project={resource.data} onAccepted={onAccepted} onLater={onLater} />;
}

export function AddProject(): React.JSX.Element {
  const { t } = useWords();
  const navigate = useNavigate();
  const resume = useQuery().get('project');
  const [project, setProject] = useState<Project | null>(null);
  const [ticket, setTicket] = useState<TicketSummary | null>(null);
  // The address names the project while its setup is unsettled, so that a reload comes back to it.
  const added = (p: Project): void => {
    setProject(p);
    navigate(`/projects/add?project=${encodeURIComponent(p.id)}`, { replace: true });
  };
  const accepted = (filed: TicketSummary): void => {
    setTicket(filed);
    navigate('/projects/add', { replace: true });
  };
  // "Use this" is gone once the setup is filed: the keyboard goes to the words that say so.
  const done = useRef<HTMLHeadingElement>(null);
  const filed = ticket !== null;
  useEffect(() => {
    if (filed) done.current?.focus();
  }, [filed]);
  const toList = (): void => {
    navigate('/projects');
  };
  if (ticket !== null) {
    return (
      <div className="projects">
        <h1 tabIndex={-1} ref={done}>
          {t('projects.done.title')}
        </h1>
        <p className="projects__lead">{t('projects.done.checked', { title: ticket.title })}</p>
        <div className="projects__actions">
          <Button
            onClick={() => {
              navigate('/');
            }}
          >
            {t('projects.done.ask')}
          </Button>
          <Link to={`/requests/${encodeURIComponent(ticket.id)}`} className="projects__link">{t('projects.done.see')}</Link>
          <Button variant="text" onClick={toList}>
            {t('projects.done.projects')}
          </Button>
        </div>
      </div>
    );
  }
  if (project !== null) return <Proposal project={project} onAccepted={accepted} onLater={toList} />;
  if (resume !== null && resume !== '') {
    return <Resume id={resume} onAccepted={accepted} onLater={toList} />;
  }
  return <Wizard onAdded={added} />;
}
