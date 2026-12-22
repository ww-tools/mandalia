// The Needs you page (spec 11-app 4.5): one list, oldest first. Each entry has its question, its choices as
// buttons with the recommended one marked, and what happens if nobody answers.
import { useRef } from 'react';
import { useResource } from '../../api/hooks.ts';
import { useNavigate } from '../../app/router.tsx';
import { useShell } from '../../app/shell.tsx';
import { EmptyState, ErrorState, Loading } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { NeedItem } from './NeedItem.tsx';
import './request.css';

export function NeedsYouPage(): React.JSX.Element {
  const { t } = useWords();
  const navigate = useNavigate();
  const { projectFilter } = useShell();
  const heading = useRef<HTMLHeadingElement>(null);
  const { resource, reload } = useResource(
    async (c, signal) => (await c.call('GET /needs-you', { query: { ...(projectFilter === null ? {} : { project: projectFilter }), limit: 200 }, signal })).items,
    [projectFilter],
    { refreshOn: ['ticket.', 'question.', 'approval.', 'step.'] },
  );
  const resolved = (): void => {
    reload();
    heading.current?.focus();
  };
  let content: React.JSX.Element;
  if (resource.state === 'loading') content = <Loading />;
  else if (resource.state === 'error') content = <ErrorState error={resource.error} onRetry={reload} handlers={{ go_home: () => { navigate('/'); } }} />;
  else if (resource.data.length === 0) {
    content = (
      <EmptyState
        sentence={`${t('request.needs.empty')} ${t('request.needs.empty_hint')}`}
        action={{ label: t('request.needs.empty_button'), onClick: () => { navigate('/'); } }}
      />
    );
  } else {
    const oldestFirst = [...resource.data].sort((a, b) => a.asked_at.localeCompare(b.asked_at));
    content = (
      <>
        <p className="request__quiet">{t('request.needs.intro')}</p>
        <ol className="needs-list" aria-label={t('request.needs.list')}>
          {oldestFirst.map((n) => (
            <NeedItem key={n.id} item={n} onResolved={resolved} />
          ))}
        </ol>
      </>
    );
  }
  return (
    <div className="request">
      <h1 ref={heading} tabIndex={-1} className="request__title">
        {t('request.needs.page_title')}
      </h1>
      {content}
    </div>
  );
}
