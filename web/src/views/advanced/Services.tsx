// Services: what is running for each project, how often it restarted, whether it is broken, switch on and off, and
// the link to it through the gateway.
import { useRef, useState } from 'react';
import { useAction, useResource } from '../../api/hooks.ts';
import type { ServiceInfo } from '../../api/types.ts';
import { useNavigate } from '../../app/router.tsx';
import { Button, ConfirmDialog, EmptyState, Entry, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { serviceSign } from './kinds.ts';
import { AdvancedPage, Await, Mark, useStamp, Failure } from './shared.tsx';

export function ServiceList(): React.JSX.Element {
  const { t, tn } = useWords();
  const navigate = useNavigate();
  const { resource, reload } = useResource((c, signal) => c.call('GET /services', { query: { limit: 500 }, signal }), [], { refreshOn: ['service.'] });
  return (
    <AdvancedPage heading={t('advanced.services')} current="services" intro={t('advanced.services.intro')}>
      <Await resource={resource} onRetry={reload}>
        {(page) =>
          page.items.length === 0 ? (
            <EmptyState
              sentence={t('advanced.services.empty')}
              action={{
                label: t('advanced.services.empty.button'),
                onClick: () => {
                  navigate('/projects');
                },
              }}
            />
          ) : (
            <>
              <p>{tn('advanced.services.count', page.items.length)}</p>
              <RuledList label={t('advanced.services')}>
                {page.items.map((service) => (
                  <ServiceLine key={service.id} service={service} onChanged={reload} />
                ))}
              </RuledList>
            </>
          )
        }
      </Await>
    </AdvancedPage>
  );
}

/** The gateway link is a path on the kernel's own origin, never another site or a script. */
export function isGatewayPath(route: string): boolean {
  return route.startsWith('/') && !route.startsWith('//') && !route.includes('\\');
}

function ServiceLine({ service, onChanged }: { service: ServiceInfo; onChanged: () => void }): React.JSX.Element {
  const { t } = useWords();
  const stamp = useStamp();
  const [asking, setAsking] = useState(false);
  const busy = useRef(false);
  const { action, run, reset } = useAction((c, enable: boolean) => (enable ? c.call('POST /services/{id}/enable', { params: { id: service.id } }) : c.call('POST /services/{id}/disable', { params: { id: service.id } })));
  const wanted = useRef(false);
  const change = async (enable: boolean): Promise<void> => {
    setAsking(false);
    if (busy.current) return;
    busy.current = true;
    wanted.current = enable;
    const done = await run(enable);
    busy.current = false;
    if (done !== null) onChanged();
  };
  const st = service.status;
  let word: string;
  switch (st.state) {
    case 'running':
      word = t('advanced.service.running', { since: stamp(st.since) });
      break;
    case 'starting':
      word = t('advanced.service.starting');
      break;
    case 'stopped':
      word = service.enabled ? t('advanced.service.stopped') : t('advanced.service.off');
      break;
    case 'failing':
      word = t('advanced.service.broken');
      break;
  }
  // A service may belong to mandalia itself, and may listen on no port.
  const project = service.project ?? t('advanced.actor.engine');
  const where = service.port === null ? t('advanced.service.project', { project }) : t('advanced.service.where', { project, port: service.port });
  return (
    <Entry
      title={service.name}
      detail={
        <>
          <Mark kind={serviceSign(st.state)} label={word} />
          <span>{where}</span>
          {st.state === 'failing' && <span>{t('advanced.service.restarts', { n: st.restarts_last_hour })}</span>}
        </>
      }
    >
      {st.state === 'failing' && <p className="adv__sentence">{st.reason}</p>}
      <div className="adv__buttons">
        {service.enabled ? (
          <Button
            variant="second"
            onClick={() => {
              reset();
              setAsking(true);
            }}
          >
            {t('advanced.service.disable', { name: service.name })}
          </Button>
        ) : (
          <Button
            variant="main"
            off={action.state === 'running'}
            onClick={() => {
              void change(true);
            }}
          >
            {t('advanced.service.enable', { name: service.name })}
          </Button>
        )}
        {st.state === 'running' && service.route !== null && isGatewayPath(service.route) && (
          <a className="adv__open" href={service.route} target="_blank" rel="noopener noreferrer">
            {t('advanced.service.open', { name: service.name })}
          </a>
        )}
      </div>
      {action.state === 'failed' && (
        <Failure
          error={action.error}
          onRetry={() => {
            void change(wanted.current);
          }}
          onDismiss={reset}
          onReload={() => {
            reset();
            onChanged();
          }}
        />
      )}
      {asking && (
        <ConfirmDialog
          title={t('advanced.service.disable_title', { name: service.name })}
          lose={t('advanced.service.disable_lose')}
          confirmLabel={t('advanced.service.disable_confirm')}
          cancelLabel={t('advanced.service.disable_keep')}
          onCancel={() => {
            setAsking(false);
          }}
          onConfirm={() => {
            void change(false);
          }}
        />
      )}
    </Entry>
  );
}
