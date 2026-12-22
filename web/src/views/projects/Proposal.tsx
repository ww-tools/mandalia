// The project-setup proposal (spec 11-app 4.2): what mandalia found, each check's result in plain words, and Use this.
import { useCallback, useEffect, useRef, useState } from 'react';
import { ApiRequestError } from '../../api/errors.ts';
import { useAction } from '../../api/hooks.ts';
import type { OnboardCheck, OnboardProposal, Project, TicketSummary } from '../../api/types.ts';
import { Button, Entry, ErrorState, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';

const POLL_MS = 1500;

export function checkLine(check: OnboardCheck, t: ReturnType<typeof useWords>['t']): string {
  const result = check.result;
  switch (result.state) {
    case 'passes':
      return t('projects.proposal.found', { label: check.label, summary: result.summary });
    case 'fails':
      return t('projects.proposal.fails', { label: check.label, summary: result.summary });
    case 'not_found':
      return t('projects.proposal.missing', { label: check.label.toLowerCase() });
  }
}

export interface ProposalProps {
  project: Project;
  /** The person pressed Use this and the setup was filed as the project's first request. */
  onAccepted: (ticket: TicketSummary) => void;
  /** The person left without using it. The project stays added. */
  onLater: () => void;
}

export function Proposal({ project, onAccepted, onLater }: ProposalProps): React.JSX.Element {
  const { t } = useWords();
  const [proposal, setProposal] = useState<OnboardProposal | null>(null);
  const read = useAction((c) => c.call('POST /projects/{id}/onboard', { params: { id: project.id } }));
  const poll = useAction((c) => c.call('GET /projects/{id}/onboard', { params: { id: project.id } }));
  const accept = useAction((c) => c.call('POST /projects/{id}/onboard/accept', { params: { id: project.id } }));
  const started = useRef(false);

  const readRun = read.run;
  const pollReset = poll.reset;
  const start = useCallback((): void => {
    setProposal(null);
    pollReset();
    void readRun().then((p) => {
      if (p !== null) setProposal(p);
    });
  }, [readRun, pollReset]);
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    start();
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

  const use = (): void => {
    void accept.run().then((ticket) => {
      if (ticket !== null) onAccepted(ticket);
    });
  };

  if (read.action.state === 'failed') return <Failed error={read.action.error} onRetry={start} onLater={onLater} />;
  if (poll.action.state === 'failed') return <Failed error={poll.action.error} onRetry={start} onLater={onLater} />;
  if (proposal === null || proposal.state === 'reading') {
    return (
      <div className="projects">
        <h1>{t('projects.proposal.title')}</h1>
        <p className="projects__status" role="status">
          {t('projects.add.reading')}
        </p>
      </div>
    );
  }
  if (proposal.state === 'failed') {
    return <Failed error={new ApiRequestError(422, proposal.error)} onRetry={start} onLater={onLater} />;
  }
  const ready = proposal;
  return (
    <div className="projects">
      <h1>{t('projects.proposal.title')}</h1>
      <p className="projects__lead">{t('projects.proposal.lead', { project: project.name })}</p>
      <RuledList label={t('projects.proposal.list')}>
        {ready.checks.map((c) => (
          <Entry key={c.id} title={checkLine(c, t)} />
        ))}
      </RuledList>
      {ready.nothing_checks && <p className="projects__status">{t('projects.no_checks')}</p>}
      <details className="projects__section">
        <summary>{t('projects.proposal.details')}</summary>
        {ready.checks
          .filter((c) => c.command !== null)
          .map((c) => (
            <p key={c.id}>
              {t('projects.proposal.runs', { label: c.label })}
              {': '}
              <span className="projects__cmd">{c.command}</span>
            </p>
          ))}
        <p>{t('projects.proposal.saved')}</p>
        <pre className="projects__pre">{ready.manifest}</pre>
      </details>
      {accept.action.state === 'failed' && <ErrorState error={accept.action.error} onRetry={use} />}
      <div className="projects__actions">
        <Button onClick={use} disabled={accept.action.state === 'running'}>
          {t('projects.use_this')}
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

