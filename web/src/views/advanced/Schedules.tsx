// Schedules: when each one fires next and last fired, switch on and off, run now.
import { useRef } from 'react';
import { useAction, useResource } from '../../api/hooks.ts';
import type { ScheduleInfo } from '../../api/types.ts';
import { Link, useNavigate } from '../../app/router.tsx';
import { Button, EmptyState, Entry, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { runSign } from './kinds.ts';
import { AdvancedPage, Await, Mark, Stamp, Failure } from './shared.tsx';
import { CATCH_UP_WORDS, OVERLAP_WORDS, RUN_WORDS } from './words-maps.ts';

export function ScheduleList(): React.JSX.Element {
  const { t, tn } = useWords();
  const navigate = useNavigate();
  const { resource, reload } = useResource((c, signal) => c.call('GET /schedules', { query: { limit: 500 }, signal }), [], { refreshOn: ['schedule.', 'run.'] });
  return (
    <AdvancedPage heading={t('advanced.schedules')} current="schedules" intro={t('advanced.schedules.intro')}>
      <Await resource={resource} onRetry={reload}>
        {(page) =>
          page.items.length === 0 ? (
            <EmptyState
              sentence={t('advanced.schedules.empty')}
              action={{
                label: t('advanced.schedules.empty.button'),
                onClick: () => {
                  navigate('/projects');
                },
              }}
            />
          ) : (
            <>
              <p>{tn('advanced.schedules.count', page.items.length)}</p>
              <RuledList label={t('advanced.schedules')}>
                {page.items.map((schedule) => (
                  <ScheduleLine key={schedule.id} schedule={schedule} onChanged={reload} />
                ))}
              </RuledList>
            </>
          )
        }
      </Await>
    </AdvancedPage>
  );
}

function ScheduleLine({ schedule, onChanged }: { schedule: ScheduleInfo; onChanged: () => void }): React.JSX.Element {
  const { t, tk } = useWords();
  const toggle = useAction((c, enable: boolean) => (enable ? c.call('POST /schedules/{id}/enable', { params: { id: schedule.id } }) : c.call('POST /schedules/{id}/disable', { params: { id: schedule.id } })));
  const now = useAction((c) => c.call('POST /schedules/{id}/run', { params: { id: schedule.id } }));
  const busy = useRef(false);
  const wanted = useRef(false);
  const flip = async (enable: boolean): Promise<void> => {
    if (busy.current) return;
    busy.current = true;
    wanted.current = enable;
    const done = await toggle.run(enable);
    busy.current = false;
    if (done !== null) onChanged();
  };
  const firing = useRef(false);
  const fire = async (): Promise<void> => {
    if (firing.current) return;
    firing.current = true;
    const done = await now.run();
    firing.current = false;
    if (done !== null) onChanged();
  };
  return (
    <Entry
      title={t('advanced.schedule.title', { name: schedule.name, when: schedule.when })}
      detail={
        <>
          <Mark kind={schedule.enabled ? 'ok' : 'later'} label={schedule.enabled ? t('advanced.schedule.on') : t('advanced.schedule.off')} />
          <span>{t('advanced.schedule.project', { project: schedule.project })}</span>
          <code>{schedule.cron}</code>
        </>
      }
    >
      <p className="adv__sentence">
        {schedule.next_at === null ? t('advanced.schedule.no_next') : t('advanced.schedule.next')} {schedule.next_at !== null && <Stamp iso={schedule.next_at} />}
      </p>
      <p className="adv__sentence">
        {schedule.last_run === null ? (
          t('advanced.schedule.never')
        ) : (
          <>
            {t('advanced.schedule.last')} <Stamp iso={schedule.last_run.at} /> <Mark kind={runSign(schedule.last_run.state)} label={tk(RUN_WORDS[schedule.last_run.state])} />{' '}
            <Link to={`/advanced/runs/${encodeURIComponent(schedule.last_run.run)}`}>{schedule.last_run.run}</Link>
          </>
        )}
      </p>
      <p className="adv__sentence">{t('advanced.schedule.rules', { overlap: tk(OVERLAP_WORDS[schedule.overlap]), catch_up: tk(CATCH_UP_WORDS[schedule.catch_up]) })}</p>
      <div className="adv__buttons">
        <Button
          variant={schedule.enabled ? 'second' : 'main'}
          off={toggle.action.state === 'running'}
          onClick={() => {
            void flip(!schedule.enabled);
          }}
        >
          {schedule.enabled ? t('advanced.schedule.disable', { name: schedule.name }) : t('advanced.schedule.enable', { name: schedule.name })}
        </Button>
        <Button
          variant="second"
          off={now.action.state === 'running'}
          onClick={() => {
            void fire();
          }}
        >
          {t('advanced.schedule.run_now', { name: schedule.name })}
        </Button>
      </div>
      {now.action.state === 'done' && (
        <p role="status">
          {t('advanced.schedule.started')} <Link to={`/advanced/runs/${encodeURIComponent(now.action.result.id)}`}>{now.action.result.id}</Link>
        </p>
      )}
      {toggle.action.state === 'failed' && (
        <Failure
          error={toggle.action.error}
          onRetry={() => {
            void flip(wanted.current);
          }}
          onDismiss={toggle.reset}
          onReload={() => {
            toggle.reset();
            onChanged();
          }}
        />
      )}
      {now.action.state === 'failed' && (
        <Failure
          error={now.action.error}
          onRetry={() => {
            void fire();
          }}
          onDismiss={now.reset}
          onReload={() => {
            now.reset();
            onChanged();
          }}
        />
      )}
    </Entry>
  );
}
