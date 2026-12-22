import { useState } from 'react';
import { useResource } from '../api/hooks.ts';
import { useWords } from '../words/index.ts';
import { Button } from './Button.tsx';
import { Loading, ErrorState } from './States.tsx';

export interface FolderListProps {
  /** Where to start; empty shows the starting places. */
  start?: string;
  /** Called with the folder the person settled on. */
  onUse: (path: string) => void;
  /** Called when the person leaves the chooser without choosing. */
  onCancel?: () => void;
}

/**
 * The in-page folder chooser (spec 10 section 1). Names of folders only, never files. It asks the kernel
 * (`GET /folders`), so the choice is made on the computer the kernel runs on, and it is the same on every system.
 */
export function FolderList({ start = '', onUse, onCancel }: FolderListProps): React.JSX.Element {
  const { t } = useWords();
  const [path, setPath] = useState(start);
  const { resource, reload } = useResource((c, signal) => c.call('GET /folders', { query: { path }, signal }), [path]);
  if (resource.state === 'loading') return <Loading />;
  if (resource.state === 'error') return <ErrorState error={resource.error} onRetry={reload} />;
  const listing = resource.data;
  const atTop = listing.path === '';
  return (
    <section className="ui-folders" aria-label={t('ui.folders.title')}>
      <p className="ui-folders__where">{atTop ? t('ui.folders.roots') : t('ui.folders.current', { path: listing.path })}</p>
      {listing.folders.length === 0 ? (
        <p className="ui-folders__none">{t('ui.folders.none')}</p>
      ) : (
        <ul className="ui-folders__list">
          {listing.folders.map((f) => (
            <li key={f.path}>
              <button
                type="button"
                className="ui-folders__item"
                aria-label={t('ui.folders.open', { name: f.name })}
                onClick={() => {
                  setPath(f.path);
                }}
              >
                {f.name}
              </button>
            </li>
          ))}
        </ul>
      )}
      <div className="ui-folders__actions">
        {!atTop && (
          <Button
            variant="second"
            onClick={() => {
              setPath(listing.parent ?? '');
            }}
          >
            {t('ui.folders.up')}
          </Button>
        )}
        {!atTop && (
          <Button
            variant="main"
            onClick={() => {
              onUse(listing.path);
            }}
          >
            {t('ui.folders.use')}
          </Button>
        )}
        {onCancel !== undefined && (
          <Button variant="text" onClick={onCancel}>
            {t('ui.dialog.cancel')}
          </Button>
        )}
      </div>
    </section>
  );
}
