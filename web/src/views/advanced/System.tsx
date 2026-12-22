// System: the heartbeat and its tick phases, problems (clear, replay), workers, version and upgrade state, and the
// doctor's checks with their Repair buttons. Each part reads for itself, so one failing does not hide the others.
import { useRef, useState } from 'react';
import { useApi } from '../../api/context.tsx';
import { useAction, useResource } from '../../api/hooks.ts';
import { useStreamEvents } from '../../api/stream.tsx';
import type { AboutInfo, DoctorCheck, Incident, Worker } from '../../api/types.ts';
import { Link } from '../../app/router.tsx';
import { Button, EmptyState, Entry, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';


import { workerSign } from './kinds.ts';
import { AdvancedPage, Await, Fact, Facts, Mark, Stamp, useStamp, Failure } from './shared.tsx';
import { WORKER_WORDS } from './words-maps.ts';

export function SystemView(): React.JSX.Element {
  const { t } = useWords();
  return (
    <AdvancedPage heading={t('advanced.system')} current="system" intro={t('advanced.system.intro')}>
      <Heartbeat />
      <Problems />
      <Workers />
      <Version />
      <Doctor />
    </AdvancedPage>
  );
}

function Part({ id, title, children }: { id: string; title: string; children: React.ReactNode }): React.JSX.Element {
  return (
    <section className="adv-part" aria-labelledby={id}>
      <h2 id={id} className="adv__section">
        {title}
      </h2>
      {children}
    </section>
  );
}

// ---------------------------------------------------------------- heartbeat

function Heartbeat(): React.JSX.Element {
  const { t } = useWords();
  const api = useApi();
  const { resource, reload } = useResource((_c, signal) => api.call('GET /heartbeat', { signal }), []);
  const last = useRef(0);
  // The heartbeat is read again on a tick, at most every ten seconds.
  useStreamEvents((m) => {
    if (m.type !== 'tick') return;
    const at = Date.parse(m.at);
    if (at - last.current < 10000) return;
    last.current = at;
    reload();
  });
  return (
    <Part id="adv-heartbeat" title={t('advanced.heartbeat.title')}>
      <Await resource={resource} onRetry={reload}>
        {(beat) => (
          <>
            <Facts>
              <Fact label={t('advanced.heartbeat.last')}>{beat.last_tick_at === null ? t('advanced.heartbeat.never') : <Stamp iso={beat.last_tick_at} />}</Fact>
              <Fact label={t('advanced.heartbeat.every')}>{t('advanced.heartbeat.seconds', { n: beat.tick_seconds })}</Fact>
            </Facts>
            {beat.phases.length === 0 ? (
              <p>{t('advanced.heartbeat.no_phases')}</p>
            ) : (
              <RuledList label={t('advanced.heartbeat.phases')}>
                {beat.phases.map((p) => (
                  <Entry
                    key={p.name}
                    title={p.name}
                    detail={
                      <>
                        <Mark kind={p.state === 'ok' ? 'ok' : p.state === 'slow' ? 'needs_you' : 'stuck'} label={p.state === 'ok' ? t('advanced.phase.ok') : p.state === 'slow' ? t('advanced.phase.slow') : t('advanced.phase.failed')} />
                        <span>{t('advanced.phase.took', { ms: p.last_ms })}</span>
                      </>
                    }
                  />
                ))}
              </RuledList>
            )}
            <Button variant="second" onClick={reload}>
              {t('advanced.heartbeat.again')}
            </Button>
          </>
        )}
      </Await>
    </Part>
  );
}

// ---------------------------------------------------------------- problems

function Problems(): React.JSX.Element {
  const { t, tn } = useWords();
  const { resource, reload } = useResource((c, signal) => c.call('GET /incidents', { query: { limit: 500 }, signal }), [], { refreshOn: ['incident.'] });
  return (
    <Part id="adv-problems" title={t('advanced.problems.title')}>
      <Await resource={resource} onRetry={reload}>
        {(page) =>
          page.items.length === 0 ? (
            <p>{t('advanced.problems.empty')}</p>
          ) : (
            <>
              <p>{tn('advanced.problems.count', page.items.filter((i) => i.status.state === 'open').length)}</p>
              <RuledList label={t('advanced.problems.title')}>
                {page.items.map((i) => (
                  <ProblemLine key={i.id} incident={i} onChanged={reload} />
                ))}
              </RuledList>
            </>
          )
        }
      </Await>
    </Part>
  );
}

function ProblemLine({ incident, onChanged }: { incident: Incident; onChanged: () => void }): React.JSX.Element {
  const { t } = useWords();
  const [replay, setReplay] = useState(false);
  const busy = useRef(false);
  const { action, run, reset } = useAction((c) => c.call('POST /incidents/{id}/clear', { params: { id: incident.id } }));
  const status = incident.status;
  const clear = async (): Promise<void> => {
    if (busy.current) return;
    busy.current = true;
    const done = await run();
    busy.current = false;
    if (done !== null) onChanged();
  };
  return (
    <Entry
      margin={<Stamp iso={status.opened_at} />}
      title={incident.summary}
      detail={
        status.state === 'open' ? (
          <Mark kind="stuck" label={t('advanced.problem.open')} />
        ) : (
          <Mark kind="ok" label={status.by === 'you' ? t('advanced.problem.cleared_you') : t('advanced.problem.cleared_engine')} />
        )
      }
    >
      {incident.cause !== null && <p className="adv__sentence">{t('advanced.problem.cause', { cause: incident.cause })}</p>}
      {incident.key !== null && <p className="adv__sentence">{t('advanced.problem.key', { key: incident.key })}</p>}
      {incident.ticket !== null && (
        <p className="adv__sentence">
          {t('advanced.problem.ticket')} <Link to={`/advanced/tickets/${encodeURIComponent(incident.ticket)}`}>{incident.ticket}</Link>
        </p>
      )}
      <div className="adv__buttons">
        {status.state === 'open' && (
          <Button
            variant="main"
            off={action.state === 'running'}
            onClick={() => {
              void clear();
            }}
          >
            {t('advanced.problem.clear', { id: incident.id })}
          </Button>
        )}
        {incident.replayable && (
          <Button
            variant="second"
            aria-expanded={replay}
            onClick={() => {
              setReplay((r) => !r);
            }}
          >
            {replay ? t('advanced.problem.hide_replay', { id: incident.id }) : t('advanced.problem.replay', { id: incident.id })}
          </Button>
        )}
      </div>
      {action.state === 'failed' && (
        <Failure
          error={action.error}
          onRetry={() => {
            void clear();
          }}
          onDismiss={reset}
          onReload={() => {
            reset();
            onChanged();
          }}
        />
      )}
      {replay && <Replay incident={incident.id} />}
    </Entry>
  );
}

function Replay({ incident }: { incident: string }): React.JSX.Element {
  const { t } = useWords();
  const { resource, reload } = useResource((c, signal) => c.call('GET /incidents/{id}/replay', { params: { id: incident }, signal }), [incident]);
  return (
    <Await resource={resource} onRetry={reload}>
      {(r) => (
        <ol className="adv-replay" aria-label={t('advanced.problem.replay_label', { id: incident })}>
          {r.steps.map((s, i) => (
            <li key={`${s.at}-${i}`} className="adv-replay__step">
              <Stamp iso={s.at} /> <span>{s.sentence}</span>
              {s.detail !== null && <code className="adv-replay__detail">{s.detail}</code>}
            </li>
          ))}
        </ol>
      )}
    </Await>
  );
}

// ---------------------------------------------------------------- workers

function Workers(): React.JSX.Element {
  const { t, tn } = useWords();
  const { resource, reload } = useResource((c, signal) => c.call('GET /runners', { query: { limit: 500 }, signal }), [], { refreshOn: ['worker.', 'runner.'] });
  const token = useAction((c) => c.call('POST /runners/tokens'));
  return (
    <Part id="adv-workers" title={t('advanced.workers.title')}>
      <Await resource={resource} onRetry={reload}>
        {(page) =>
          page.items.length === 0 ? (
            <p>{t('advanced.workers.empty')}</p>
          ) : (
            <>
              <p>{tn('advanced.workers.count', page.items.length)}</p>
              <RuledList label={t('advanced.workers.title')}>
                {page.items.map((w) => (
                  <WorkerLine key={w.id} worker={w} />
                ))}
              </RuledList>
            </>
          )
        }
      </Await>
      <div className="adv__buttons">
        <Button
          variant="second"
          off={token.action.state === 'running'}
          onClick={() => {
            void token.run();
          }}
        >
          {t('advanced.workers.token')}
        </Button>
      </div>
      {token.action.state === 'done' && (
        <div role="status" className="adv-token">
          <p>{t('advanced.workers.token_once')}</p>
          <p>
            <code>{token.action.result.token}</code>
          </p>
          <p>{t('advanced.workers.token_expires')} <Stamp iso={token.action.result.expires_at} /></p>
          <Button variant="second" onClick={token.reset}>
            {t('advanced.workers.token_done')}
          </Button>
        </div>
      )}
      {token.action.state === 'failed' && (
        <Failure
          error={token.action.error}
          onRetry={() => {
            void token.run();
          }}
          onDismiss={token.reset}
          onReload={() => {
            token.reset();
            reload();
          }}
        />
      )}
    </Part>
  );
}

function WorkerLine({ worker }: { worker: Worker }): React.JSX.Element {
  const { t, tk } = useWords();
  return (
    <Entry
      title={worker.builtin ? t('advanced.worker.builtin', { name: worker.name }) : worker.name}
      detail={
        <>
          <Mark kind={workerSign(worker.state)} label={tk(WORKER_WORDS[worker.state])} />
          <span>{t('advanced.worker.capacity', { used: worker.used, capacity: worker.capacity })}</span>
          <span>{worker.labels.length === 0 ? t('advanced.worker.no_labels') : t('advanced.worker.labels', { labels: worker.labels.join(', ') })}</span>
          <span>
            {t('advanced.worker.seen')} <Stamp iso={worker.last_seen} />
          </span>
        </>
      }
    />
  );
}

// ---------------------------------------------------------------- version and upgrade

function Version(): React.JSX.Element {
  const { t } = useWords();
  const { resource, reload } = useResource((c, signal) => c.call('GET /about', { signal }), []);
  return (
    <Part id="adv-version" title={t('advanced.version.title')}>
      <Await resource={resource} onRetry={reload}>
        {(about) => (
          <Facts>
            <Fact label={t('advanced.version.version')}>{about.version}</Fact>
            <Fact label={t('advanced.version.digest')}>
              <code>{about.engine_digest}</code>
            </Fact>
            <Fact label={t('advanced.version.fingerprint')}>
              <code>{about.settings_fingerprint}</code>
            </Fact>
            <Fact label={t('advanced.version.upgrade')}>
              <UpgradeWords upgrade={about.upgrade} />
            </Fact>
          </Facts>
        )}
      </Await>
    </Part>
  );
}

function UpgradeWords({ upgrade }: { upgrade: AboutInfo['upgrade'] }): React.JSX.Element {
  const { t } = useWords();
  const stamp = useStamp();
  switch (upgrade.state) {
    case 'idle':
      return <>{upgrade.checked_at === null ? t('advanced.upgrade.never') : t('advanced.upgrade.idle', { when: stamp(upgrade.checked_at) })}</>;
    case 'checking':
      return <>{t('advanced.upgrade.checking')}</>;
    case 'available':
      return (
        <>
          {t('advanced.upgrade.available', { version: upgrade.version })} {upgrade.needs_approval ? t('advanced.upgrade.needs_approval') : t('advanced.upgrade.automatic')} {upgrade.notes}
        </>
      );
    case 'applying':
      return <>{t('advanced.upgrade.applying', { version: upgrade.version })}</>;
    case 'refused':
      return <>{t('advanced.upgrade.refused', { reason: upgrade.reason })}</>;
  }
}

// ---------------------------------------------------------------- the doctor

function Doctor(): React.JSX.Element {
  const { t } = useWords();
  const api = useApi();
  const { resource, reload } = useResource((_c, signal) => api.call('GET /doctor', { signal }), []);
  return (
    <Part id="adv-doctor" title={t('advanced.doctor.title')}>
      {resource.state === 'loading' && <Loading />}
      {resource.state === 'error' && <Failure error={resource.error} onRetry={reload} />}
      {resource.state === 'ready' &&
        (resource.data.checks.length === 0 ? (
          <EmptyState sentence={t('advanced.doctor.empty')} action={{ label: t('advanced.doctor.again'), onClick: reload }} />
        ) : (
          <>
            <p>
              {t('advanced.doctor.checked')} <Stamp iso={resource.data.checked_at} />
            </p>
            <RuledList label={t('advanced.doctor.title')}>
              {resource.data.checks.map((c) => (
                <CheckLine key={c.id} check={c} onRepaired={reload} />
              ))}
            </RuledList>
            <Button variant="second" onClick={reload}>
              {t('advanced.doctor.again')}
            </Button>
          </>
        ))}
    </Part>
  );
}

function CheckLine({ check, onRepaired }: { check: DoctorCheck; onRepaired: () => void }): React.JSX.Element {
  const { t } = useWords();
  const api = useApi();
  const { action, run, reset } = useAction((_c) => api.call('POST /doctor/{id}/repair', { params: { id: check.id } }));
  const repair = async (): Promise<void> => {
    const done = await run();
    if (done !== null) onRepaired();
  };
  return (
    <Entry
      title={check.label}
      detail={
        <>
          <Mark kind={check.state === 'ok' ? 'ok' : check.state === 'warn' ? 'needs_you' : 'stuck'} label={check.state === 'ok' ? t('advanced.check.ok') : check.state === 'warn' ? t('advanced.check.warn') : t('advanced.check.fail')} />
          <span>{check.message}</span>
        </>
      }
    >
      {check.repair !== null && (
        <>
          <p className="adv__sentence">{check.repair.effect}</p>
          <div className="adv__buttons">
            <Button
              variant="main"
              off={action.state === 'running'}
              onClick={() => {
                void repair();
              }}
            >
              {t('advanced.doctor.repair', { label: check.label })}
            </Button>
          </div>
        </>
      )}
      {action.state === 'failed' && (
        <Failure
          error={action.error}
          onRetry={() => {
            void repair();
          }}
          onDismiss={reset}
          onReload={() => {
            reset();
            onRepaired();
          }}
        />
      )}
    </Entry>
  );
}
