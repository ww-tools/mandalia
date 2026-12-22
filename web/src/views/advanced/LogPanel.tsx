// The log of one attempt, with a live tail: while the attempt runs, the panel asks for what is new every few seconds
// and adds it at the end. "Stop following" holds it still; "Follow" starts again from where it stopped.
import { useEffect, useRef, useState } from 'react';
import { useApi } from '../../api/context.tsx';
import { toApiError } from '../../api/errors.ts';
import type { ApiRequestError } from '../../api/errors.ts';
import { Button, ErrorState } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';

export interface LogPanelProps {
  attempt: string;
  /** Which attempt, for the label. */
  number: number;
  /** Time between reads while the attempt runs. */
  pollMs?: number;
}

export function LogPanel({ attempt, number, pollMs = 2000 }: LogPanelProps): React.JSX.Element {
  const { t } = useWords();
  const client = useApi();
  const [text, setText] = useState('');
  const [done, setDone] = useState(false);
  const [read, setRead] = useState(false);
  const [follow, setFollow] = useState(true);
  const [error, setError] = useState<ApiRequestError | null>(null);
  const [again, setAgain] = useState(0);
  const next = useRef(0);

  useEffect(() => {
    let live = true;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const abort = new AbortController();
    const step = async (): Promise<void> => {
      try {
        const chunk = await client.call('GET /attempts/{id}/log', { params: { id: attempt }, query: { from: next.current }, signal: abort.signal });
        if (!live) return;
        if (chunk.text !== '') setText((before) => before + chunk.text);
        next.current = chunk.next;
        setRead(true);
        setError(null);
        setDone(chunk.done);
        if (!chunk.done && follow) {
          timer = setTimeout(() => {
            void step();
          }, pollMs);
        }
      } catch (e) {
        if (live) setError(toApiError(e));
      }
    };
    void step();
    return () => {
      live = false;
      abort.abort();
      if (timer !== null) clearTimeout(timer);
    };
  }, [client, attempt, follow, pollMs, again]);

  const label = t('advanced.log.title', { n: number });
  return (
    <section className="adv-log" aria-label={label}>
      {error !== null && (
        <ErrorState
          error={error}
          onRetry={() => {
            setAgain((n) => n + 1);
          }}
        />
      )}
      {error === null && read && text === '' && <p>{t('advanced.log.empty')}</p>}
      {text !== '' && (
        <pre className="adv-log__text" role="log" tabIndex={0} aria-label={label}>
          {text}
        </pre>
      )}
      {error === null && read && (
        <div className="adv-log__bar">
          <span role="status">{done ? t('advanced.log.done') : follow ? t('advanced.log.live') : t('advanced.log.held')}</span>
          {!done && (
            <Button
              variant="second"
              onClick={() => {
                setFollow((f) => !f);
              }}
            >
              {follow ? t('advanced.log.stop') : t('advanced.log.follow')}
            </Button>
          )}
        </div>
      )}
    </section>
  );
}
