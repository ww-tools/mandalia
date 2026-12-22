// Tickets: the list, and one ticket as one ordered trace (timeline, attempts with outcome and cost, logs, criteria
// results with their evidence, the diff). The engine's own words are allowed here (U8).
import { ExtensionSlot } from '../../extensions/ExtensionSlot.tsx';
import { useState } from 'react';
import { useApi } from '../../api/context.tsx';
import { useResource } from '../../api/hooks.ts';
import type { AttemptSummary, CriterionResult, DiffFile, TicketDetail, TicketSummary, TimelineEntry } from '../../api/types.ts';
import { Link, useNavigate, useParams } from '../../app/router.tsx';
import { useFormat } from '../../format/useFormat.ts';
import { Button, Entry, EmptyState, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';


import { attemptSign, criterionSign } from './kinds.ts';
import { LogPanel } from './LogPanel.tsx';
import { AdvancedPage, Await, Fact, Facts, Mark, Stamp, Failure } from './shared.tsx';
import { actorName, ATTEMPT_WORDS, CRITERION_KIND_WORDS, CRITERION_WORDS, EFFORT_WORDS, STAGE_WORDS } from './words-maps.ts';

export function TicketList(): React.JSX.Element {
  const { t, tn } = useWords();
  const navigate = useNavigate();
  const { resource, reload } = useResource((c, signal) => c.call('GET /tickets', { query: { limit: 500 }, signal }), [], { refreshOn: ['ticket.'] });
  return (
    <AdvancedPage heading={t('advanced.tickets')} current="tickets" intro={t('advanced.tickets.intro')}>
      <Await resource={resource} onRetry={reload}>
        {(page) =>
          page.items.length === 0 ? (
            <EmptyState
              sentence={t('advanced.tickets.empty')}
              action={{
                label: t('advanced.tickets.empty.button'),
                onClick: () => {
                  navigate('/');
                },
              }}
            />
          ) : (
            <>
              <p>{tn('advanced.tickets.count', page.items.length)}</p>
              <RuledList label={t('advanced.tickets')}>
                {page.items.map((ticket) => (
                  <TicketLine key={ticket.id} ticket={ticket} />
                ))}
              </RuledList>
            </>
          )
        }
      </Await>
    </AdvancedPage>
  );
}

function TicketLine({ ticket }: { ticket: TicketSummary }): React.JSX.Element {
  const { t, tk } = useWords();
  const navigate = useNavigate();
  return (
    <Entry
      title={t('advanced.ticket.line', { id: ticket.id, title: ticket.title })}
      detail={t('advanced.ticket.line_detail', { project: ticket.project, stage: tk(STAGE_WORDS[ticket.stage]) })}
      onClick={() => {
        navigate(`/advanced/tickets/${encodeURIComponent(ticket.id)}`);
      }}
    />
  );
}

// ---------------------------------------------------------------- one ticket

type TraceItem =
  | { kind: 'timeline'; at: string; order: number; entry: TimelineEntry }
  | { kind: 'attempt'; at: string; order: number; attempt: AttemptSummary };

/** Where an attempt that no worker has taken yet stands: after everything that has happened. */
const FAR_AHEAD = '9999-12-31T00:00:00Z';

/** One list, oldest first: what the ticket's own timeline says and each attempt, at the time it started. */
export function buildTrace(ticket: Pick<TicketDetail, 'timeline' | 'attempts'>): TraceItem[] {
  const items: TraceItem[] = [
    ...ticket.timeline.map((entry): TraceItem => ({ kind: 'timeline', at: entry.at, order: entry.seq, entry })),
    ...ticket.attempts.map((attempt): TraceItem => ({ kind: 'attempt', at: attempt.started_at ?? FAR_AHEAD, order: 100000 + attempt.number, attempt })),
  ];
  return items.sort((a, b) => {
    const byTime = Date.parse(a.at) - Date.parse(b.at);
    return byTime !== 0 ? byTime : a.order - b.order;
  });
}

export function TicketDetailView(): React.JSX.Element {
  const { t } = useWords();
  const { id } = useParams();
  const ticketId = id ?? '';
  const { resource, reload } = useResource((c, signal) => c.call('GET /tickets/{id}', { params: { id: ticketId }, signal }), [ticketId], {
    refreshOn: ['ticket.', 'attempt.', 'run.'],
  });
  const heading = resource.state === 'ready' ? t('advanced.ticket.heading', { id: resource.data.id, title: resource.data.title }) : t('advanced.ticket');
  return (
    <AdvancedPage heading={heading} current="tickets">
      <p>
        <Link to="/advanced/tickets">{t('advanced.ticket.all')}</Link>
      </p>
      <Await resource={resource} onRetry={reload}>
        {(ticket) => <TicketBody ticket={ticket} />}
      </Await>
      <ExtensionSlot slot="ticket.panel" attributes={{ 'ticket-id': ticketId }} headings />
    </AdvancedPage>
  );
}

function TicketBody({ ticket }: { ticket: TicketDetail }): React.JSX.Element {
  const { t, tn, tk } = useWords();
  const format = useFormat();
  const trace = buildTrace(ticket);
  return (
    <>
      <Facts>
        <Fact label={t('advanced.fact.project')}>{ticket.project_name}</Fact>
        <Fact label={t('advanced.fact.stage')}>{tk(STAGE_WORDS[ticket.stage])}</Fact>
        <Fact label={t('advanced.fact.effort')}>{tk(EFFORT_WORDS[ticket.effort])}</Fact>
        <Fact label={t('advanced.fact.kind')}>{ticket.kind === 'change' ? t('advanced.kind.change') : t('advanced.kind.task')}</Fact>
        <Fact label={t('advanced.fact.cost')}>{format.money(ticket.cost)}</Fact>
        <Fact label={t('advanced.fact.commit')}>{ticket.merged_commit === null ? t('advanced.fact.no_commit') : <code>{ticket.merged_commit}</code>}</Fact>
        <Fact label={t('advanced.fact.run')}>{ticket.run === null ? t('advanced.fact.no_run') : <Link to={`/advanced/runs/${encodeURIComponent(ticket.run)}`}>{ticket.run}</Link>}</Fact>
        <Fact label={t('advanced.fact.needs')}>{ticket.deps.length === 0 ? t('advanced.fact.no_deps') : ticket.deps.join(', ')}</Fact>
      </Facts>
      <p className="adv__sentence">{ticket.stage_sentence}</p>

      <h2 className="adv__section">{t('advanced.trace.title')}</h2>
      <p>{t('advanced.trace.intro')}</p>
      {trace.length === 0 ? (
        <p>{t('advanced.trace.empty')}</p>
      ) : (
        <RuledList label={t('advanced.trace.title')}>
          {trace.map((item) => (item.kind === 'timeline' ? <TimelineLine key={`t${item.entry.seq}`} entry={item.entry} /> : <AttemptLine key={item.attempt.id} attempt={item.attempt} />))}
        </RuledList>
      )}
      <p className="adv__sentence">{tn('advanced.trace.attempts', ticket.attempts.length)}</p>

      <h2 className="adv__section">{t('advanced.criteria.title')}</h2>
      {ticket.criteria.length === 0 ? (
        <p>{t('advanced.criteria.empty')}</p>
      ) : (
        <RuledList label={t('advanced.criteria.title')}>
          {ticket.criteria.map((c) => (
            <CriterionLine key={c.id} criterion={c} />
          ))}
        </RuledList>
      )}

      <h2 className="adv__section">{t('advanced.diff.title')}</h2>
      <DiffSection ticket={ticket.id} />
    </>
  );
}

function TimelineLine({ entry }: { entry: TimelineEntry }): React.JSX.Element {
  const { t } = useWords();
  return <Entry margin={<Stamp iso={entry.at} />} title={entry.sentence} detail={actorName(entry.actor, t('advanced.actor.you'), t('advanced.actor.engine'))} />;
}

function AttemptLine({ attempt }: { attempt: AttemptSummary }): React.JSX.Element {
  const { t, tk } = useWords();
  const format = useFormat();
  const [open, setOpen] = useState(false);
  return (
    <Entry
      margin={attempt.started_at === null ? t('advanced.fact.not_yet') : <Stamp iso={attempt.started_at} />}
      title={attempt.role === null ? t('advanced.attempt.title_plain', { n: attempt.number }) : t('advanced.attempt.title', { n: attempt.number, role: attempt.role })}
      detail={
        <>
          <Mark kind={attemptSign(attempt.state)} label={tk(ATTEMPT_WORDS[attempt.state])} />
          <span>{t('advanced.attempt.cost', { cost: format.money(attempt.cost) })}</span>
          <span>{t('advanced.attempt.step', { step: attempt.step })}</span>
        </>
      }
    >
      <p className="adv__sentence">{attempt.summary}</p>
      <Button
        variant="second"
        aria-expanded={open}
        onClick={() => {
          setOpen((o) => !o);
        }}
      >
        {open ? t('advanced.log.hide', { n: attempt.number }) : t('advanced.log.show', { n: attempt.number })}
      </Button>
      {open && <LogPanel attempt={attempt.id} number={attempt.number} />}
    </Entry>
  );
}

function CriterionLine({ criterion }: { criterion: CriterionResult }): React.JSX.Element {
  const { t, tk } = useWords();
  const result = criterion.result;
  const evidence = result.state === 'passed' || result.state === 'failed' ? result.evidence : null;
  return (
    <Entry
      title={criterion.sentence}
      detail={
        <>
          <Mark kind={criterionSign(result.state)} label={tk(CRITERION_WORDS[result.state])} />
          <span>{tk(CRITERION_KIND_WORDS[criterion.kind])}</span>
        </>
      }
    >
      <p className="adv__sentence">{t('advanced.criteria.check', { detail: criterion.detail })}</p>
      {result.state === 'skipped' && <p>{t('advanced.criteria.reason', { reason: result.reason })}</p>}
      {(result.state === 'passed' || result.state === 'failed') && (
        <p>{evidence === null ? t('advanced.criteria.no_evidence') : t('advanced.criteria.evidence', { evidence })}</p>
      )}
    </Entry>
  );
}

function DiffSection({ ticket }: { ticket: string }): React.JSX.Element {
  const { t, tn } = useWords();
  const api = useApi();
  const { resource, reload } = useResource((_c, signal) => api.call('GET /tickets/{id}/diff', { params: { id: ticket }, signal }), [ticket], { refreshOn: ['ticket.'] });
  switch (resource.state) {
    case 'loading':
      return <Loading />;
    case 'error':
      return <Failure error={resource.error} onRetry={reload} />;
    case 'ready':
      break;
  }
  const diff = resource.data;
  if (diff.files.length === 0) return <p>{t('advanced.diff.none')}</p>;
  return (
    <>
      <p>{diff.commit === null ? t('advanced.diff.branch') : t('advanced.diff.commit', { commit: diff.commit })}</p>
      <p>{tn('advanced.diff.files', diff.files.length)}</p>
      <RuledList label={t('advanced.diff.title')}>
        {diff.files.map((f) => (
          <DiffLine key={f.path} file={f} />
        ))}
      </RuledList>
      {diff.left_out > 0 && <p>{tn('advanced.diff.left_out', diff.left_out)}</p>}
    </>
  );
}

function DiffLine({ file }: { file: DiffFile }): React.JSX.Element {
  const { t } = useWords();
  return (
    <Entry title={<code>{file.path}</code>} detail={t('advanced.diff.counts', { added: file.added, removed: file.removed })}>
      <details className="adv-diff">
        <summary className="adv-diff__summary">{t('advanced.diff.show', { path: file.path })}</summary>
        <pre className="adv-diff__patch" tabIndex={0} aria-label={t('advanced.diff.patch', { path: file.path })}>
          {file.patch}
        </pre>
      </details>
    </Entry>
  );
}
