// Home: "Your requests" and "Activity" (spec 14 section 4, drawing 12). With no project yet the only thing on the
// page is Add a project (spec 11-app 4.1).
import { ExtensionSlot } from '../../extensions/ExtensionSlot.tsx';
import { useCallback, useRef, useState } from 'react';
import { useResource } from '../../api/hooks.ts';
import { Greeting } from '../../app/Greeting.tsx';
import { useNavigate } from '../../app/router.tsx';
import { useShell } from '../../app/shell.tsx';
import { useStatus } from '../../app/status.tsx';
import { useFormat } from '../../format/useFormat.ts';
import { Button, EmptyState, ErrorState, Loading, Meter } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { ActivityPane } from './ActivityPane.tsx';
import { AskArea } from './AskArea.tsx';
import { Board } from './Board.tsx';
import { readNeeds, readTickets } from './data.ts';
import { NeedsYou } from './NeedsYou.tsx';
import './home.css';

const WATCH = ['ticket.', 'question.', 'approval.', 'step.', 'run.', 'attempt.', 'project.'] as const;

export function HomePage(): React.JSX.Element {
  const { t } = useWords();
  const fmt = useFormat();
  const navigate = useNavigate();
  const shell = useShell();
  const { status, resume } = useStatus();
  const { projects, projectFilter, selectedTicket, selectTicket, activityShown, setActivityShown } = shell;
  const [epoch, setEpoch] = useState(0);
  const bump = useCallback(() => {
    setEpoch((n) => n + 1);
  }, []);
  const askRoot = useRef<HTMLDivElement>(null);

  const ready = projects.state === 'ready' && projects.data.length > 0;
  const { resource: tickets } = useResource((c, signal) => readTickets(c, projectFilter, signal), [projectFilter, epoch], { refreshOn: WATCH, enabled: ready });
  const { resource: needs } = useResource((c, signal) => readNeeds(c, projectFilter, signal), [projectFilter, epoch], { refreshOn: WATCH, enabled: ready });

  if (projects.state === 'loading') return <Loading />;
  if (projects.state === 'error') return <ErrorState error={projects.error} onRetry={shell.reloadProjects} />;
  if (projects.data.length === 0) {
    return (
      <EmptyState
        sentence={`${t('home.noproject.title')} ${t('home.noproject.body')}`}
        action={{
          label: t('home.noproject.button'),
          onClick: () => {
            navigate('/projects/add');
          },
        }}
      />
    );
  }

  const focusAsk = (): void => {
    askRoot.current?.querySelector<HTMLInputElement>('input[type="text"]')?.focus();
  };
  const selected = tickets.state === 'ready' ? (tickets.data.find((x) => x.id === selectedTicket) ?? null) : null;

  let board: React.JSX.Element;
  if (tickets.state === 'loading') board = <Loading />;
  else if (tickets.state === 'error') board = <ErrorState error={tickets.error} onRetry={bump} />;
  else {
    board = (
      <Board
        tickets={tickets.data}
        selected={selectedTicket}
        onSelect={selectTicket}
        now={status === null ? new Date() : new Date(status.now)}
        workers={status === null ? null : { busy: status.counts.workers_busy, total: status.counts.workers_total }}
        onWrite={focusAsk}
      />
    );
  }

  return (
    <div className="home">
      <div className="home__main">
        {status?.paused === true && (
          <section className="home-paused" aria-label={t('home.paused.title')}>
            <p className="home-paused__text">
              <strong>{t('home.paused.title')}</strong> {t('home.paused.body')}
            </p>
            <Button
              variant="second"
              onClick={() => {
                void resume();
              }}
            >
              {t('home.paused.resume')}
            </Button>
          </section>
        )}
        <AskArea projects={projects.data} chosen={projectFilter} onChanged={bump} rootRef={askRoot} lead={<Greeting />} />
        {needs.state === 'ready' && <NeedsYou items={needs.data} onChanged={bump} />}
        {needs.state === 'error' && <ErrorState error={needs.error} onRetry={bump} />}
        <div className="home__board">{board}</div>
        <ExtensionSlot slot="dashboard.widget" headings />
        {status !== null && status.usage.length > 0 && (
          <section className="home-usage" aria-label={t('home.usage.region')}>
            {status.usage.map((m) => {
              let percent: number | null = null;
              if (m.unit.kind === 'percent') percent = m.unit.used_percent;
              else if (m.unit.kind === 'money' && m.unit.limit !== null && m.unit.limit.amount > 0) percent = (m.unit.spent.amount / m.unit.limit.amount) * 100;
              return <Meter key={m.account} label={m.label} percent={percent} resets={m.resets_at === null ? null : fmt.date(m.resets_at)} />;
            })}
          </section>
        )}
      </div>
      {activityShown && (
        <ActivityPane
          project={projectFilter}
          ticket={selectedTicket}
          ticketTitle={selected?.title ?? null}
          epoch={epoch}
          onHide={() => {
            setActivityShown(false);
          }}
          onShowAll={() => {
            selectTicket(null);
          }}
        />
      )}
    </div>
  );
}
