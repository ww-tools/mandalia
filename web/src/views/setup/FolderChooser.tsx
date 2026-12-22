// The folder list inside the page (spec 10 section 1): names of folders only, never files, served by the setup
// program on this computer. A path can always be typed instead.
import { useCallback, useEffect, useRef, useState } from 'react';
import { Button, Dialog, Loading } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { ProblemBox } from './Parts.tsx';
import { problemFromError } from './problems.ts';
import type { WizardApi } from './client.ts';
import { joinFolder } from './folderCheck.ts';
import type { Listing, OsName } from './types.ts';

export interface FolderChooserProps {
  client: WizardApi;
  os: OsName;
  title: string;
  start: string;
  onUse: (path: string) => void;
  onCancel: () => void;
}

export function FolderChooser({ client, os, title, start, onUse, onCancel }: FolderChooserProps): React.JSX.Element {
  const { t } = useWords();
  const [path, setPath] = useState(start);
  const [listing, setListing] = useState<Listing | null>(null);
  const [error, setError] = useState<unknown>(null);

  // Only the newest request may answer: a slow list for a folder already left must not replace the one on screen.
  const latest = useRef(0);
  useEffect(
    () => () => {
      latest.current = -1;
    },
    [],
  );
  const load = useCallback(
    (where: string): void => {
      const mine = ++latest.current;
      setError(null);
      client.folders(where).then(
        (next) => {
          if (latest.current === mine) setListing(next);
        },
        (e: unknown) => {
          if (latest.current === mine) setError(e);
        },
      );
    },
    [client],
  );
  useEffect(() => {
    load(path);
  }, [path, load]);

  const actions = (
    <>
      {listing !== null && listing.path !== '' && (
        <Button
          variant="main"
          onClick={() => {
            onUse(listing.path);
          }}
        >
          {t('ui.folders.use')}
        </Button>
      )}
      <Button variant="text" onClick={onCancel}>
        {t('ui.dialog.cancel')}
      </Button>
    </>
  );

  return (
    <Dialog title={title} onClose={onCancel} actions={actions}>
      {error !== null && (
        <ProblemBox
          problem={problemFromError(error, () => {
            load(path);
          })}
        />
      )}
      {error === null && listing === null && <Loading />}
      {error === null && listing !== null && (
        <div className="setup-chooser">
          <p className="setup-chooser__where">{listing.path === '' ? t('ui.folders.roots') : t('ui.folders.current', { path: listing.path })}</p>
          {listing.note !== '' && <p className="ui-field__help">{listing.note}</p>}
          {listing.more && <p className="ui-field__help">{t('setup.chooser.more')}</p>}
          <div className="setup-chooser__places">
            {listing.places.map((p) => (
              <Button
                key={p.path}
                variant="second"
                onClick={() => {
                  setPath(p.path);
                }}
              >
                {p.label}
              </Button>
            ))}
          </div>
          {listing.parent !== '' && (
            <Button
              variant="text"
              onClick={() => {
                setPath(listing.parent);
              }}
            >
              {t('ui.folders.up')}
            </Button>
          )}
          {listing.folders.length === 0 ? (
            <p className="ui-folders__none">{t('ui.folders.none')}</p>
          ) : (
            <ul className="ui-folders__list" aria-label={t('ui.folders.title')}>
              {listing.folders.map((name) => (
                <li key={name}>
                  <button
                    type="button"
                    className="ui-folders__item"
                    aria-label={t('ui.folders.open', { name })}
                    onClick={() => {
                      setPath(joinFolder(listing.path, name, os));
                    }}
                  >
                    {name}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      )}
    </Dialog>
  );
}
