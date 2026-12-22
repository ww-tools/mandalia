// About: the version, the engine digest (the same on every installation of this version, A29), the settings
// fingerprint, upgrade state, Check for a new version, how to remove mandalia, the typeface licences, "not signed".
import { useEffect, useRef, useState } from 'react';
import { useAction, useResource } from '../../api/hooks.ts';
import type { UpgradeState } from '../../api/types.ts';
import { LICENCES } from '../../about/licences.ts';
import { useFormat } from '../../format/useFormat.ts';
import { Button, ConfirmDialog, Dialog, ErrorState, FolderList, Loading } from '../../ui/index.ts';
import { useWords } from '../../words/index.ts';
import { SectionFields } from './SectionFields.tsx';

function UpgradeLine({ upgrade, onInstall }: { upgrade: UpgradeState; onInstall: (version: string) => void }): React.JSX.Element {
  const { t } = useWords();
  const fmt = useFormat();
  switch (upgrade.state) {
    case 'idle':
      return <p>{upgrade.checked_at === null ? t('settings.about.upgrade.idle') : t('settings.about.upgrade.idle_checked', { when: fmt.since(upgrade.checked_at) })}</p>;
    case 'checking':
      return <p role="status">{t('settings.about.upgrade.checking')}</p>;
    case 'available':
      return (
        <div>
          <p>{t('settings.about.upgrade.available', { version: upgrade.version })}</p>
          <p>{upgrade.notes}</p>
          {upgrade.needs_approval && <p className="set-note">{t('settings.about.upgrade.needs_approval')}</p>}
          <div className="set-actions">
            <Button
              variant="main"
              onClick={() => {
                onInstall(upgrade.version);
              }}
            >
              {t('settings.about.upgrade.install', { version: upgrade.version })}
            </Button>
          </div>
        </div>
      );
    case 'applying':
      return <p role="status">{t('settings.about.upgrade.applying', { version: upgrade.version })}</p>;
    case 'refused':
      return <p role="alert">{t('settings.about.upgrade.refused', { reason: upgrade.reason })}</p>;
  }
}

export function AboutSection(): React.JSX.Element {
  const { t } = useWords();
  const { resource, reload } = useResource((c, signal) => c.call('GET /about', { signal }), [], { refreshOn: ['upgrade.'] });
  const [choosing, setChoosing] = useState(false);
  const [installing, setInstalling] = useState<string | null>(null);
  const check = useAction((c, path: string) => c.call('POST /upgrade/check', { body: { path } }));
  const approve = useAction((c) => c.call('POST /upgrade/approve'));
  const checked = useRef('');
  // What a check or an approval answered is shown at once, and only until the kernel's own state is read again
  // (an upgrade event reloads it), so a later change is never hidden behind an old answer.
  const fresh = resource.state === 'ready' ? resource.data : null;
  const resetCheck = check.reset;
  const resetApprove = approve.reset;
  useEffect(() => {
    if (fresh !== null) {
      resetCheck();
      resetApprove();
    }
  }, [fresh, resetCheck, resetApprove]);

  if (resource.state === 'loading') return <Loading />;
  if (resource.state === 'error') return <ErrorState error={resource.error} onRetry={reload} />;
  const about = resource.data;
  let upgrade: UpgradeState = about.upgrade;
  if (check.action.state === 'done') upgrade = check.action.result;
  if (approve.action.state === 'done') upgrade = approve.action.result;
  const signed = about.flags['signed'] === true;

  return (
    <>
      <p>{t('settings.about.version', { version: about.version })}</p>
      <section className="set-block" aria-labelledby="about-digest">
        <h3 id="about-digest">{t('settings.about.digest_title')}</h3>
        <p className="set-mono">{about.engine_digest}</p>
        <p className="set-note">{t('settings.about.digest_note')}</p>
      </section>
      <section className="set-block" aria-labelledby="about-print">
        <h3 id="about-print">{t('settings.about.fingerprint_title')}</h3>
        <p className="set-mono">{about.settings_fingerprint}</p>
        <p className="set-note">{t('settings.about.fingerprint_note')}</p>
      </section>
      <section className="set-block" aria-labelledby="about-upgrade">
        <h3 id="about-upgrade">{t('settings.about.upgrade_title')}</h3>
        <UpgradeLine upgrade={upgrade} onInstall={setInstalling} />
        {check.action.state === 'failed' && (
          <ErrorState
            error={check.action.error}
            onRetry={() => {
              void check.run(checked.current);
            }}
            handlers={{
              dismiss: () => {
                check.reset();
                setChoosing(true);
              },
            }}
          />
        )}
        {approve.action.state === 'failed' && (
          <ErrorState
            error={approve.action.error}
            // Reading the version again puts this away, so what is repeated is what was agreed to.
            onRetry={() => {
              void approve.run();
            }}
            handlers={{
              dismiss: approve.reset,
              reload: () => {
                approve.reset();
                reload();
              },
            }}
          />
        )}
        <div className="set-actions">
          <Button
            variant="second"
            onClick={() => {
              setChoosing(true);
            }}
          >
            {t('settings.about.check')}
          </Button>
        </div>
      </section>
      <section className="set-block" aria-labelledby="about-signed">
        <h3 id="about-signed">{signed ? t('settings.about.signed.yes') : t('settings.about.signed.not')}</h3>
        {!signed && <p>{t('settings.about.signed.not_note')}</p>}
      </section>
      <section className="set-block" aria-labelledby="about-remove">
        <h3 id="about-remove">{t('settings.about.remove_title')}</h3>
        <p>{t('settings.about.remove_body')}</p>
        <p>{t('settings.about.remove_safe')}</p>
      </section>
      <section className="set-block" aria-labelledby="about-licences">
        <h3 id="about-licences">{t('settings.about.licences_title')}</h3>
        {LICENCES.map((l) => (
          <details key={l.pkg} className="set-licence">
            <summary>{t('settings.about.licence_line', { family: l.family, version: l.version, licence: l.licence })}</summary>
            <p className="set-note">{t('settings.about.licences_show')}</p>
            <pre className="set-raw" tabIndex={0}>
              {l.text}
            </pre>
          </details>
        ))}
        {about.licences.length > 0 && (
          <>
            <h4>{t('settings.about.other_licences')}</h4>
            <ul>
              {about.licences.map((l) => (
                <li key={l.name}>
                  {l.name}: {l.licence}
                </li>
              ))}
            </ul>
          </>
        )}
      </section>
      <SectionFields section="about" />
      {choosing && (
        <Dialog
          title={t('settings.about.check_title')}
          onClose={() => {
            setChoosing(false);
          }}
        >
          <p>{t('settings.about.check_body')}</p>
          <FolderList
            onUse={(path) => {
              setChoosing(false);
              checked.current = path;
              void check.run(path);
            }}
            onCancel={() => {
              setChoosing(false);
            }}
          />
        </Dialog>
      )}
      {installing !== null && (
        <ConfirmDialog
          title={t('settings.about.install_title', { version: installing })}
          lose={t('settings.about.install_body')}
          confirmLabel={t('settings.about.upgrade.install', { version: installing })}
          cancelLabel={t('settings.about.install_keep')}
          onCancel={() => {
            setInstalling(null);
          }}
          onConfirm={() => {
            setInstalling(null);
            void approve.run();
          }}
        />
      )}
    </>
  );
}
