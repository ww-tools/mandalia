// Activity: ruled like a notebook with the time in the margin, newest first, one sentence a line, each line
// opening to its exact command, file or change. It is for reading, not for acting (rule 5).
import { useEffect, useRef, useState } from 'react';
import { useApi } from '../../api/context.tsx';
import { useResource } from '../../api/hooks.ts';
import type { ActivityDetail, ActivityLine, Id } from '../../api/types.ts';
import { toApiError } from '../../api/errors.ts';
import { useFormat } from '../../format/useFormat.ts';
import { usePreferences } from '../../theme/preferences.tsx';
import { MarginLine } from '../../signs/index.tsx';
import { Button, Entry, ErrorState, Loading, RuledList, Tabs } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { readActivity } from './data.ts';

type Scope = 'everything' | 'one';

function Detail({ detail }: { detail: ActivityDetail | null }): React.JSX.Element {
  const { t } = useWords();
  if (detail === null) return <p className="home-act__none">{t('home.activity.no_detail')}</p>;
  switch (detail.kind) {
    case 'command':
      return (
        <div className="home-act__box">
          <p className="home-act__label">{t('home.activity.detail.command')}</p>
          <code className="home-act__command">{detail.command}</code>
          {detail.output !== null && (
            <>
              <p className="home-act__label">{t('home.activity.detail.output')}</p>
              <code className="home-act__command">{detail.output}</code>
            </>
          )}
        </div>
      );
    case 'file':
      return (
        <div className="home-act__box">
          <p className="home-act__label">{t('home.activity.detail.file')}</p>
          <code className="home-act__command">{detail.path}</code>
          <p className="home-act__label">{t('home.activity.detail.file_change')}</p>
          <p className="home-act__plain">{detail.change}</p>
        </div>
      );
    case 'change':
      return (
        <div className="home-act__box">
          <p className="home-act__plain">{detail.summary}</p>
          <ul className="home-act__files">
            {detail.files.map((f) => (
              <li key={f.path}>
                <code className="home-act__command">{t('home.activity.detail.files', { path: f.path, added: f.added, removed: f.removed })}</code>
              </li>
            ))}
          </ul>
        </div>
      );
  }
}

function Sentence({ line }: { line: ActivityLine }): React.JSX.Element {
  const { t } = useWords();
  const a = line.actor;
  let who: string | null = null;
  if (a !== null) {
    if (a.kind === 'role') who = a.name;
    else if (a.kind === 'mandalia') who = t('app.name');
  }
  return (
    <span>
      {who !== null && <i className="home-act__actor">{who}</i>}
      {who !== null && ' '}
      {line.sentence}
    </span>
  );
}

export interface ActivityPaneProps {
  project: Id | null;
  /** The request selected on the board, if any. */
  ticket: Id | null;
  ticketTitle: string | null;
  /** Bumped by the page when something it did changes the record. */
  epoch: number;
  onHide: () => void;
  onShowAll: () => void;
}

export function ActivityPane({ project, ticket, ticketTitle, epoch, onHide, onShowAll }: ActivityPaneProps): React.JSX.Element {
  const { t } = useWords();
  const fmt = useFormat();
  const api = useApi();
  const { personal } = usePreferences();
  const [scope, setScope] = useState<Scope>('everything');
  const [open, setOpen] = useState<ReadonlySet<number>>(new Set());
  const [older, setOlder] = useState<{ lines: ActivityLine[]; next: string | null } | null>(null);
  const [olderError, setOlderError] = useState<unknown>(null);

  // Selecting a request on the board shows only its lines; letting go shows everything again.
  const lastTicket = useRef<Id | null>(null);
  useEffect(() => {
    if (ticket !== lastTicket.current) {
      lastTicket.current = ticket;
      setScope(ticket === null ? 'everything' : 'one');
    }
  }, [ticket]);

  const one = scope === 'one';
  const wanted = one ? ticket : null;
  const waiting = one && ticket === null;

  const { resource, reload } = useResource(
    (c, signal) => readActivity(c, project, wanted, signal),
    [project, wanted, epoch],
    { refreshOn: ['ticket.', 'question.', 'approval.', 'step.', 'run.', 'attempt.', 'draft.'], enabled: !waiting },
  );

  // Earlier pages belong to one query; a new query starts again.
  useEffect(() => {
    setOlder(null);
    setOlderError(null);
  }, [project, wanted, epoch]);

  const lines = resource.state === 'ready' ? [...resource.data.lines, ...(older?.lines ?? [])] : [];
  const next = older !== null ? older.next : resource.state === 'ready' ? resource.data.next : null;

  // An answer for an earlier question (another project, another request) must not land on the new one.
  const queryKey = `${project ?? ''}|${wanted ?? ''}|${epoch}`;
  const currentKey = useRef(queryKey);
  currentKey.current = queryKey;
  const loadMore = (): void => {
    if (next === null) return;
    const asked = queryKey;
    setOlderError(null);
    api
      .call('GET /activity', { query: { ...(project === null ? {} : { project }), ...(wanted === null ? {} : { ticket: wanted }), limit: 50, after: next } })
      .then((p) => {
        if (currentKey.current !== asked) return;
        setOlder((o) => ({ lines: [...(o?.lines ?? []), ...p.items], next: p.next }));
      })
      .catch((e: unknown) => {
        if (currentKey.current !== asked) return;
        setOlderError(toApiError(e));
      });
  };

  const isOpen = (l: ActivityLine): boolean => {
    const byDefault = personal.activity.detail === 'with-commands' && l.detail !== null && l.detail.kind === 'command';
    return open.has(l.seq) ? !byDefault : byDefault;
  };
  const toggle = (l: ActivityLine): void => {
    setOpen((s) => {
      const n = new Set(s);
      if (n.has(l.seq)) n.delete(l.seq);
      else n.add(l.seq);
      return n;
    });
  };

  let body: React.JSX.Element;
  if (waiting) {
    body = <p className="home-act__hint">{t('home.activity.pick_one')}</p>;
  } else if (resource.state === 'loading') {
    body = <Loading />;
  } else if (resource.state === 'error') {
    body = <ErrorState error={resource.error} onRetry={reload} />;
  } else if (lines.length === 0) {
    body = <p className="home-act__hint">{one ? t('home.activity.empty_one') : t('home.activity.empty')}</p>;
  } else {
    body = (
      <>
        <RuledList label={t('home.activity.title')}>
          {lines.map((l) => {
            const opened = isOpen(l);
            return (
              <Entry
                key={l.seq}
                margin={fmt.time(l.at)}
                title={<Sentence line={l} />}
                selected={opened}
                opens
                onClick={() => {
                  toggle(l);
                }}
              >
                {opened && <Detail detail={l.detail} />}
              </Entry>
            );
          })}
        </RuledList>
        {next !== null && (
          <div className="home-act__more">
            <Button variant="text" onClick={loadMore}>
              {t('home.activity.more')}
            </Button>
          </div>
        )}
        {olderError !== null && <ErrorState error={olderError} onRetry={loadMore} />}
      </>
    );
  }

  return (
    <aside className="home-act" aria-label={t('home.activity.title')}>
      <MarginLine left="4.4rem" />
      <div className="home-act__head">
        <h2 className="home-act__title">{t('home.activity.title')}</h2>
        <Button variant="text" aria-label={t('home.activity.hide_label')} onClick={onHide}>
          {t('home.activity.hide')}
        </Button>
      </div>
      <div className="home-act__tabs">
        <Tabs
          small
          label={t('home.activity.scope')}
          value={scope}
          items={[
            { id: 'everything', label: t('home.activity.tab_everything') },
            { id: 'one', label: t('home.activity.tab_one') },
          ]}
          onChange={(id) => {
            setScope(id === 'one' ? 'one' : 'everything');
            if (id !== 'one' && ticket !== null) onShowAll();
          }}
        />
        {one && ticket !== null && ticketTitle !== null && <p className="home-act__selected">{t('home.activity.selected', { title: ticketTitle })}</p>}
      </div>
      <div className="home-act__scroll">{body}</div>
      <div className="home-act__who">
        <h3>{t('home.activity.who_title')}</h3>
        <p>{t('home.activity.who_body')}</p>
      </div>
    </aside>
  );
}
