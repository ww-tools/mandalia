// Workers: the worker on this computer (generated fields), the workers now, and a one-time code for one on another
// computer. The code is shown once and never again.
import { useState } from 'react';
import { useAction, useResource } from '../../api/hooks.ts';
import type { Worker } from '../../api/types.ts';
import { useFormat } from '../../format/useFormat.ts';
import { Button, Dialog, EmptyState, Entry, ErrorState, Loading, RuledList } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { SectionFields } from './SectionFields.tsx';

function WorkerEntry({ worker }: { worker: Worker }): React.JSX.Element {
  const { t, tk } = useWords();
  const fmt = useFormat();
  return (
    <Entry title={worker.name} detail={`${tk(`settings.workers.state.${worker.state}`)}. ${t('settings.workers.use', { used: worker.used, capacity: worker.capacity })} ${t('settings.workers.last_seen', { when: fmt.since(worker.last_seen) })}`} />
  );
}

function CodeDialog({ code, expires, onClose }: { code: string; expires: string; onClose: () => void }): React.JSX.Element {
  const { t } = useWords();
  const fmt = useFormat();
  const [copied, setCopied] = useState(false);
  return (
    <Dialog
      title={t('settings.workers.code_title')}
      onClose={onClose}
      actions={
        <>
          <Button variant="main" onClick={onClose}>
            {t('settings.workers.done')}
          </Button>
          <Button
            variant="second"
            onClick={() => {
              // Copying can be refused (no permission, no secure page): then the person copies it by hand.
              void Promise.resolve()
                .then(() => navigator.clipboard.writeText(code))
                .then(() => {
                  setCopied(true);
                })
                .catch(() => {
                  setCopied(false);
                });
            }}
          >
            {t('settings.workers.copy')}
          </Button>
        </>
      }
    >
      <p>{t('settings.workers.code_body')}</p>
      <p className="set-code" aria-label={t('settings.workers.code_label')}>
        {code}
      </p>
      <p className="set-note">{t('settings.workers.code_expires', { when: fmt.time(expires) })}</p>
      {copied && <p role="status">{t('settings.workers.copied')}</p>}
    </Dialog>
  );
}

export function WorkersSection(): React.JSX.Element {
  const { t } = useWords();
  const { resource, reload } = useResource(async (c, signal) => (await c.call('GET /runners', { query: { limit: 100 }, signal })).items, [], { refreshOn: ['runner.', 'worker.'] });
  const token = useAction((c) => c.call('POST /runners/tokens'));
  const makeCode = (): void => {
    if (token.action.state === 'running') return;
    void token.run();
  };
  let list: React.JSX.Element;
  if (resource.state === 'loading') list = <Loading />;
  else if (resource.state === 'error') list = <ErrorState error={resource.error} onRetry={reload} />;
  else if (resource.data.length === 0) list = <EmptyState sentence={t('settings.workers.empty')} action={{ label: t('settings.workers.add'), onClick: makeCode }} />;
  else
    list = (
      <>
        <RuledList label={t('settings.workers.title')}>
          {resource.data.map((w) => (
            <WorkerEntry key={w.id} worker={w} />
          ))}
        </RuledList>
        <div className="set-actions">
          <Button variant="second" onClick={makeCode}>
            {t('settings.workers.add')}
          </Button>
        </div>
      </>
    );
  return (
    <>
      <SectionFields section="workers" />
      <section className="set-block" aria-labelledby="set-workers">
        <h3 id="set-workers">{t('settings.workers.title')}</h3>
        {list}
        {token.action.state === 'failed' && <ErrorState error={token.action.error} onRetry={makeCode} />}
      </section>
      {token.action.state === 'done' && <CodeDialog code={token.action.result.token} expires={token.action.result.expires_at} onClose={token.reset} />}
    </>
  );
}
