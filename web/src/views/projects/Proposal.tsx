// The project-setup proposal (spec 11-app 4.2): what mandalia found, each check's result in plain words, and Use this.
import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiRequestError } from '../../api/errors.ts';
import { useAction } from '../../api/hooks.ts';
import { useStatus } from '../../app/status.tsx';
import type { OnboardCheck, OnboardProposal, Project, TicketSummary } from '../../api/types.ts';
import { Button, Entry, ErrorState, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { ChecksEditor, checksProblem, cleanChecks } from './ChecksEditor.tsx';
import { parseManifest, writeManifest } from './manifest.ts';

const POLL_MS = 1500;

function kindName(check: OnboardCheck, t: ReturnType<typeof useWords>['t']): string {
  return check.kind === 'other' ? check.label : t(`projects.proposal.kind.${check.kind}`);
}

function checkLine(check: OnboardCheck, t: ReturnType<typeof useWords>['t']): string {
  const result = check.result;
  const label = kindName(check, t);
  switch (result.state) {
    case 'passes':
      return t('projects.proposal.found', { label, summary: result.summary });
    case 'fails':
      return t('projects.proposal.fails', { label, summary: result.summary });
    case 'not_found':
      if (check.command === null) return t('projects.proposal.missing', { label: label.toLowerCase() });
      return t('projects.proposal.untried', { label, reason: result.reason ?? t('projects.proposal.untried_why') });
  }
}

interface ProposalProps {
  project: Project;
  /** The person pressed Use this and the setup was filed as the project's first request. */
  onAccepted: (ticket: TicketSummary) => void;
  /** The person left without using it. The project stays added. */
  onLater: () => void;
}

export function Proposal({ project, onAccepted, onLater }: ProposalProps): React.JSX.Element {
  const { t } = useWords();
  const [proposal, setProposal] = useState<OnboardProposal | null>(null);
  // A reading that is going on, or a proposal that is waiting, is taken as it is: only when there is neither is the
  // project read again, so that a reload or coming back does not spend another reading.
  const read = useAction(async (c, again: boolean) => {
    if (!again) {
      try {
        return await c.call('GET /projects/{id}/onboard', { params: { id: project.id } });
      } catch (e) {
        if (!(e instanceof ApiRequestError) || e.status !== 404) throw e;
      }
    }
    return c.call('POST /projects/{id}/onboard', { params: { id: project.id } });
  });
  const poll = useAction((c) => c.call('GET /projects/{id}/onboard', { params: { id: project.id } }));
  const accept = useAction((c) => c.call('POST /projects/{id}/onboard/accept', { params: { id: project.id } }));
  const [changing, setChanging] = useState(false);
  const cameBack = useRef(false);
  const heading = useRef<HTMLHeadingElement>(null);
  const { status, resume } = useStatus();
  const started = useRef(false);

  const readRun = read.run;
  const pollReset = poll.reset;
  const start = useCallback(
    (again: boolean): void => {
      setProposal(null);
      pollReset();
      void readRun(again).then((p) => {
        if (p !== null) setProposal(p);
      });
    },
    [readRun, pollReset],
  );
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    start(false);
  }, [start]);

  // While the project is still being read, ask again until it is done.
  const reading = proposal?.state === 'reading';
  const pollRun = poll.run;
  useEffect(() => {
    if (!reading) return;
    const timer = setTimeout(() => {
      void pollRun().then((p) => {
        if (p !== null) setProposal(p);
      });
    }, POLL_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [reading, proposal, pollRun]);

  const using = useRef(false);
  // A new screen takes the keyboard when the button that led to it is gone, and on the way back from changing.
  const ready = proposal?.state === 'ready';
  useEffect(() => {
    if (!ready || changing) return;
    if (cameBack.current || document.activeElement === document.body) heading.current?.focus();
    cameBack.current = false;
  }, [ready, changing]);
  const use = (): void => {
    if (using.current) return;
    using.current = true;
    void accept.run().then((ticket) => {
      using.current = false;
      if (ticket !== null) onAccepted(ticket);
    });
  };
  // A reading that failed is asked for anew; a look that failed only looks again.
  const readAnew = (): void => {
    start(true);
  };
  const lookAgain = (): void => {
    start(false);
  };

  if (read.action.state === 'failed') return <Failed error={read.action.error} onRetry={lookAgain} onLater={onLater} />;
  if (poll.action.state === 'failed') return <Failed error={poll.action.error} onRetry={lookAgain} onLater={onLater} />;
  if (proposal === null || proposal.state === 'reading') {
    return (
      <div className="projects">
        <h1>{t('projects.proposal.title')}</h1>
        <p className="projects__status" role="status">
          {t('projects.add.reading')}
        </p>
        {status?.paused === true && <p className="projects__status">{t('projects.proposal.paused')}</p>}
        <div className="projects__actions">
          {status?.paused === true && (
            <Button
              variant="second"
              onClick={() => {
                void resume();
              }}
            >
              {t('app.resume')}
            </Button>
          )}
          <Button variant="text" onClick={onLater}>
            {t('projects.proposal.leave')}
          </Button>
        </div>
      </div>
    );
  }
  if (proposal.state === 'failed') {
    return <Failed error={new ApiRequestError(422, proposal.error)} onRetry={readAnew} onLater={onLater} />;
  }
  if (changing) {
    return (
      <ChangeChecks
        project={project}
        manifest={proposal.manifest}
        onSaved={onAccepted}
        onBack={() => {
          cameBack.current = true;
          setChanging(false);
        }}
      />
    );
  }
  return (
    <div className="projects">
      <h1 tabIndex={-1} ref={heading}>
        {t('projects.proposal.title')}
      </h1>
      <p className="projects__lead">{t('projects.proposal.lead', { project: project.name })}</p>
      <RuledList label={t('projects.proposal.list')}>
        {proposal.checks.map((c) => (
          <Entry key={c.id} title={checkLine(c, t)} />
        ))}
      </RuledList>
      {proposal.missing_image !== undefined && <p className="projects__status">{t('projects.proposal.image', { image: proposal.missing_image })}</p>}
      {proposal.nothing_checks && <p className="projects__status">{t('projects.no_checks')}</p>}
      <details className="projects__section">
        <summary>{t('projects.proposal.details')}</summary>
        {proposal.checks
          .filter((c) => c.command !== null)
          .map((c) => (
            <p key={c.id}>
              {t('projects.proposal.runs', { label: kindName(c, t) })}
              {': '}
              <span className="projects__cmd">{c.command}</span>
            </p>
          ))}
        <p>{t('projects.proposal.saved')}</p>
        <pre className="projects__pre">{proposal.manifest}</pre>
      </details>
      {/* A conflict means the proposal is no longer there to use: the projects show how this one stands. */}
      {accept.action.state === 'failed' && <ErrorState error={accept.action.error} onRetry={use} handlers={accept.action.error.code === 'conflict' ? { reload: onLater } : {}} />}
      <div className="projects__actions">
        <Button onClick={use} off={accept.action.state === 'running'}>
          {t('projects.use_this')}
        </Button>
        <Button
          variant="second"
          onClick={() => {
            setChanging(true);
          }}
        >
          {t('projects.proposal.change')}
        </Button>
        <Button variant="text" onClick={onLater}>
          {t('projects.proposal.later')}
        </Button>
      </div>
      {accept.action.state === 'running' && (
        <p className="projects__status" role="status">
          {t('projects.proposal.saving')}
        </p>
      )}
    </div>
  );
}

interface ChangeChecksProps {
  project: Project;
  manifest: string;
  onSaved: (ticket: TicketSummary) => void;
  onBack: () => void;
}

/** The proposed checks, changed by the person and saved the way a setup changed in Settings is saved. */
function ChangeChecks({ project, manifest, onSaved, onBack }: ChangeChecksProps): React.JSX.Element {
  const { t } = useWords();
  const [parsed] = useState(() => parseManifest(manifest));
  const [checks, setChecks] = useState(parsed.model.checks);
  const [tried, setTried] = useState(false);
  const save = useAction(async (c, text: string) => {
    const version = await c.call('GET /projects/{id}/manifest', { params: { id: project.id } }).then(
      (m) => m.version,
      (e: unknown) => {
        if (e instanceof ApiRequestError && e.status === 404) return 0;
        throw e;
      },
    );
    return c.call('POST /projects/{id}/manifest', { params: { id: project.id }, body: { text, version } });
  });
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    heading.current?.focus();
  }, []);
  const submit = (): void => {
    setTried(true);
    if (checksProblem(checks)) return;
    void save.run(writeManifest(parsed.rest, { ...parsed.model, checks: cleanChecks(checks) })).then((ticket) => {
      if (ticket !== null) onSaved(ticket);
    });
  };
  return (
    <form
      className="projects"
      onSubmit={(e) => {
        e.preventDefault();
        submit();
      }}
    >
      <h1 tabIndex={-1} ref={heading}>
        {t('projects.proposal.change.title')}
      </h1>
      <p className="projects__help">{t('projects.set.checks.help')}</p>
      <ChecksEditor checks={checks} tried={tried} onChange={setChecks} />
      {save.action.state === 'failed' && <ErrorState error={save.action.error} onRetry={submit} />}
      <div className="projects__actions">
        <Button type="submit" off={save.action.state === 'running'}>
          {t('projects.proposal.change.save')}
        </Button>
        <Button variant="text" onClick={onBack}>
          {t('projects.proposal.change.back')}
        </Button>
      </div>
    </form>
  );
}

function Failed({ error, onRetry, onLater }: { error: unknown; onRetry: () => void; onLater: () => void }): React.JSX.Element {
  const { t } = useWords();
  return (
    <div className="projects">
      <h1>{t('projects.proposal.title')}</h1>
      <ErrorState error={error} onRetry={onRetry} />
      <p className="projects__status">{t('projects.proposal.added_note')}</p>
      <div className="projects__actions">
        <Button variant="text" onClick={onLater}>
          {t('projects.proposal.later')}
        </Button>
      </div>
    </div>
  );
}

