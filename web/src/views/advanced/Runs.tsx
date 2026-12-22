// Runs and pipelines: every run with its state, and one run with its steps (what each needs, its attempts, its
// artifacts) and, on an approval step, the buttons that decide it.
import { ExtensionSlot } from '../../extensions/ExtensionSlot.tsx';
import { useRef, useState } from 'react';
import { useApi } from '../../api/context.tsx';
import { useAction, useResource } from '../../api/hooks.ts';
import type { ApprovalButton, NeedsYouItem, RunArtifact, RunSummary, StepSummary } from '../../api/types.ts';
import { Link, useNavigate, useParams } from '../../app/router.tsx';
import { Choice, Dialog, EmptyState, Button, Entry, Field, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';

import { runSign, stepSign } from './kinds.ts';
import { AdvancedPage, Await, Fact, Facts, Mark, Stamp, Failure } from './shared.tsx';
import { RUN_WORDS, STEP_WORDS } from './words-maps.ts';

type Approval = Extract<NeedsYouItem, { kind: 'approval' }>;

export function RunList(): React.JSX.Element {
  const { t, tn } = useWords();
  const navigate = useNavigate();
  const { resource, reload } = useResource((c, signal) => c.call('GET /runs', { query: { limit: 500 }, signal }), [], { refreshOn: ['run.', 'ticket.', 'step.'] });
  return (
    <AdvancedPage heading={t('advanced.runs')} current="runs" intro={t('advanced.runs.intro')}>
      <Await resource={resource} onRetry={reload}>
        {(page) =>
          page.items.length === 0 ? (
            <EmptyState
              sentence={t('advanced.runs.empty')}
              action={{
                label: t('advanced.runs.empty.button'),
                onClick: () => {
                  navigate('/');
                },
              }}
            />
          ) : (
            <>
              <p>{tn('advanced.runs.count', page.items.length)}</p>
              <RuledList label={t('advanced.runs')}>
                {page.items.map((run) => (
                  <RunLine key={run.id} run={run} />
                ))}
              </RuledList>
            </>
          )
        }
      </Await>
    </AdvancedPage>
  );
}

function RunLine({ run }: { run: RunSummary }): React.JSX.Element {
  const { t, tk } = useWords();
  const navigate = useNavigate();
  return (
    <Entry
      margin={run.started_at === null ? undefined : <Stamp iso={run.started_at} />}
      title={t('advanced.run.line', { id: run.id, pipeline: run.pipeline })}
      detail={
        <>
          <Mark kind={runSign(run.state)} label={tk(RUN_WORDS[run.state])} />
          <span>{run.ticket === null ? t('advanced.run.project', { project: run.project }) : t('advanced.run.project_ticket', { project: run.project, ticket: run.ticket })}</span>
        </>
      }
      onClick={() => {
        navigate(`/advanced/runs/${encodeURIComponent(run.id)}`);
      }}
    />
  );
}

// ---------------------------------------------------------------- one run

export function RunDetailView(): React.JSX.Element {
  const { t, tk } = useWords();
  const { id } = useParams();
  const runId = id ?? '';
  const { resource, reload } = useResource(
    async (c, signal) => {
      const [run, needs] = await Promise.all([c.call('GET /runs/{id}', { params: { id: runId }, signal }), c.call('GET /needs-you', { query: { limit: 500 }, signal })]);
      return { run, approvals: needs.items.filter((n): n is Approval => n.kind === 'approval') };
    },
    [runId],
    { refreshOn: ['run.', 'ticket.', 'step.', 'approval.'] },
  );
  const heading = resource.state === 'ready' ? t('advanced.run.heading', { id: resource.data.run.id, pipeline: resource.data.run.pipeline }) : t('advanced.runs');
  return (
    <AdvancedPage heading={heading} current="runs">
      <p>
        <Link to="/advanced/runs">{t('advanced.run.all')}</Link>
      </p>
      <Await resource={resource} onRetry={reload}>
        {({ run, approvals }) => (
          <>
            <Facts>
              <Fact label={t('advanced.fact.state')}>
                <Mark kind={runSign(run.state)} label={tk(RUN_WORDS[run.state])} />
              </Fact>
              <Fact label={t('advanced.fact.project')}>{run.project}</Fact>
              <Fact label={t('advanced.fact.ticket')}>{run.ticket === null ? t('advanced.fact.no_ticket') : <Link to={`/advanced/tickets/${encodeURIComponent(run.ticket)}`}>{run.ticket}</Link>}</Fact>
              <Fact label={t('advanced.fact.started')}>{run.started_at === null ? t('advanced.fact.not_yet') : <Stamp iso={run.started_at} />}</Fact>
              <Fact label={t('advanced.fact.ended')}>{run.ended_at === null ? t('advanced.fact.not_yet') : <Stamp iso={run.ended_at} />}</Fact>
            </Facts>
            <h2 className="adv__section">{t('advanced.steps.title')}</h2>
            {run.steps.length === 0 ? (
              <p>{t('advanced.steps.empty')}</p>
            ) : (
              <RuledList label={t('advanced.steps.title')}>
                {run.steps.map((step) => (
                  <StepLine key={step.id} step={step} names={run.steps} approval={approvals.find((a) => a.step === step.id) ?? null} ticket={run.ticket} onDecided={reload} />
                ))}
              </RuledList>
            )}
            <h2 className="adv__section">{t('advanced.artifacts.title')}</h2>
            <Artifacts run={run.id} />
          </>
        )}
      </Await>
      <ExtensionSlot slot="run.panel" attributes={{ 'run-id': runId }} headings />
    </AdvancedPage>
  );
}

interface StepLineProps {
  step: StepSummary;
  names: readonly StepSummary[];
  approval: Approval | null;
  ticket: string | null;
  onDecided: () => void;
}

function StepLine({ step, names, approval, ticket, onDecided }: StepLineProps): React.JSX.Element {
  const { t, tk } = useWords();
  const needs = step.needs.map((n) => names.find((x) => x.id === n)?.name ?? n);
  const waiting = approval !== null;
  return (
    <Entry
      title={step.name}
      detail={
        <>
          {waiting ? <Mark kind="needs_you" label={t('advanced.step.waiting_you')} /> : <Mark kind={stepSign(step.state)} label={tk(STEP_WORDS[step.state])} />}
          <span>{t('advanced.step.executor', { executor: step.executor })}</span>
          <span>{needs.length === 0 ? t('advanced.step.needs_nothing') : t('advanced.step.needs', { steps: needs.join(', ') })}</span>
        </>
      }
    >
      {step.attempts.length > 0 && (
        <p className="adv__sentence">
          {t('advanced.step.attempts', { n: step.attempts.length })}
          {ticket !== null && <> <Link to={`/advanced/tickets/${encodeURIComponent(ticket)}`}>{t('advanced.step.see_attempts')}</Link></>}
        </p>
      )}
      {approval !== null && <ApprovalControls item={approval} step={step.id} runTicket={ticket} onDecided={onDecided} />}
    </Entry>
  );
}

function ApprovalControls({ item, step, runTicket, onDecided }: { item: Approval; step: string; runTicket: string | null; onDecided: () => void }): React.JSX.Element {
  const { t } = useWords();
  const navigate = useNavigate();
  const { action, run, reset } = useAction((c, approved: boolean, note: string) => c.call('POST /approvals/{step}/decide', { params: { step }, body: note === '' ? { approved } : { approved, note } }));
  const [asking, setAsking] = useState(false);
  const busy = useRef(false);
  const [note, setNote] = useState('');
  const sent = useRef({ approved: true, text: '' });
  const decide = async (approved: boolean, text: string): Promise<void> => {
    if (busy.current) return;
    busy.current = true;
    sent.current = { approved, text };
    const done = await run(approved, text);
    busy.current = false;
    if (done !== null) {
      setAsking(false);
      setNote('');
      onDecided();
    }
  };
  const retry = (): void => {
    void decide(sent.current.approved, sent.current.text);
  };
  const reread = (): void => {
    reset();
    onDecided();
  };
  // Neither the dialog nor the choice changes while a send is on its way: its "Try again" would send what was left.
  const openNote = (open: boolean): void => {
    if (busy.current) return;
    reset();
    setAsking(open);
  };
  const options = item.buttons.map((b: ApprovalButton) => ({ id: b.action, label: b.label, recommended: b.recommended }));
  return (
    <div className="adv-approval">
      <p>{item.summary}</p>
      <Choice
        label={t('advanced.approval.label')}
        options={options}
        onPick={(id) => {
          if (id === 'approve') void decide(true, '');
          // A failed "approve" must not be repeated once the person wants changes.
          else if (id === 'ask_for_changes') openNote(true);
          else {
            const target = item.ticket ?? runTicket;
            if (target !== null) navigate(`/advanced/tickets/${encodeURIComponent(target)}`);
          }
        }}
      />
      {action.state === 'failed' && !asking && <Failure error={action.error} onRetry={retry} onDismiss={reset} onReload={reread} />}
      {asking && (
        <Dialog
          title={t('advanced.approval.changes_title')}
          onClose={() => {
            openNote(false);
          }}
          actions={
            <>
              <Button
                variant="main"
                off={action.state === 'running'}
                onClick={() => {
                  void decide(false, note.trim());
                }}
              >
                {t('advanced.approval.changes_send')}
              </Button>
              <Button
                variant="second"
                onClick={() => {
                  openNote(false);
                }}
              >
                {t('advanced.approval.changes_cancel')}
              </Button>
            </>
          }
        >
          <Field
            multiline
            label={t('advanced.approval.changes_note')}
            value={note}
            readOnly={action.state === 'running'}
            onChange={(e) => {
              if (busy.current) return;
              setNote(e.target.value);
              reset();
            }}
          />
          {action.state === 'failed' && <Failure error={action.error} onRetry={retry} onDismiss={reset} onReload={reread} />}
        </Dialog>
      )}
    </div>
  );
}

function Artifacts({ run }: { run: string }): React.JSX.Element {
  const { t, tn } = useWords();
  const api = useApi();
  const { resource, reload } = useResource((_c, signal) => api.call('GET /runs/{id}/artifacts', { params: { id: run }, signal }), [run], { refreshOn: ['run.'] });
  switch (resource.state) {
    case 'loading':
      return <Loading />;
    case 'error':
      return <Failure error={resource.error} onRetry={reload} />;
    case 'ready':
      break;
  }
  const { artifacts, left_out } = resource.data;
  const left = left_out > 0 && <p>{tn('advanced.artifacts.left_out', left_out)}</p>;
  if (artifacts.length === 0) return left || <p>{t('advanced.artifacts.empty')}</p>;
  return (
    <>
    <RuledList label={t('advanced.artifacts.title')}>
      {artifacts.map((a) => (
        <Entry key={`${a.step}-${a.name}`} title={<code>{a.name}</code>} detail={t('advanced.artifacts.detail', { step: a.step, hash: a.hash, kb: Math.max(1, Math.round(a.size_bytes / 1024)) })}>
          <ArtifactText artifact={a} />
        </Entry>
      ))}
    </RuledList>
    {left}
    </>
  );
}

/** How much of a kept file is put on the page. */
const SHOWN_CHARS = 100_000;

/** A kept file as text, read when asked for. Nothing in it is run or drawn. */
function ArtifactText({ artifact }: { artifact: RunArtifact }): React.JSX.Element {
  const { t } = useWords();
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button
        variant="second"
        aria-expanded={open}
        onClick={() => {
          setOpen((o) => !o);
        }}
      >
        {open ? t('advanced.artifacts.hide', { name: artifact.name }) : t('advanced.artifacts.show', { name: artifact.name })}
      </Button>
      {open && <ArtifactBody artifact={artifact} />}
    </>
  );
}

function ArtifactBody({ artifact }: { artifact: RunArtifact }): React.JSX.Element {
  const { t } = useWords();
  const api = useApi();
  const { resource, reload } = useResource((_c, signal) => api.blobText(artifact.hash, signal), [artifact.hash]);
  if (resource.state === 'loading') return <Loading />;
  if (resource.state === 'error') return <Failure error={resource.error} onRetry={reload} />;
  const text = resource.data;
  if (text.includes('\u0000')) return <p>{t('advanced.artifacts.binary')}</p>;
  return (
    <>
      <pre className="adv-diff__patch" tabIndex={0} aria-label={t('advanced.artifacts.text', { name: artifact.name })}>
        {text.slice(0, SHOWN_CHARS)}
      </pre>
      {text.length > SHOWN_CHARS && <p>{t('advanced.artifacts.cut')}</p>}
    </>
  );
}
