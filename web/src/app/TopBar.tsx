import { useState } from 'react';
import { PeonyMark } from '../mark/PeonyMark.tsx';
import { Button } from '../ui/Button.tsx';
import { ConfirmDialog, Dialog } from '../ui/Dialog.tsx';
import { Tabs } from '../ui/Tabs.tsx';
import { useContributions } from '../extensions/ExtensionProvider.tsx';
import { useWords } from '../words/index.ts';
import { useNavigate } from './router.tsx';
import { useShell } from './shell.tsx';
import { useStatus } from './status.tsx';

const ALL = 'all';

function PublishingControl(): React.JSX.Element {
  const { t } = useWords();
  const { status, setPublishing } = useStatus();
  const [step, setStep] = useState<'closed' | 'choose' | 'confirm'>('closed');
  const mode = status?.publishing ?? 'ask';
  const close = (): void => {
    setStep('closed');
  };
  return (
    <>
      <span className="topbar__publish">
        {mode === 'ask' ? t('app.publish.ask_lead') : t('app.publish.auto_lead')}
        <Button
          variant="text"
          aria-haspopup="dialog"
          onClick={() => {
            setStep('choose');
          }}
        >
          {mode === 'ask' ? t('app.publish.ask') : t('app.publish.auto')}
        </Button>
      </span>
      {step === 'choose' && (
        <Dialog
          title={t('app.publish.menu_title')}
          onClose={close}
          actions={
            <>
              <Button
                variant="main"
                onClick={() => {
                  void setPublishing('ask').then(close);
                }}
              >
                {t('app.publish.choose_ask')}
              </Button>
              <Button
                variant="second"
                onClick={() => {
                  setStep('confirm');
                }}
              >
                {t('app.publish.choose_auto')}
              </Button>
            </>
          }
        >
          <p>{t('app.publish.ask_lead')} {t('app.publish.ask')}</p>
        </Dialog>
      )}
      {step === 'confirm' && (
        <ConfirmDialog
          title={t('app.publish.dialog_title')}
          lose={t('app.publish.dialog_body')}
          confirmLabel={t('app.publish.dialog_confirm')}
          cancelLabel={t('app.publish.dialog_keep')}
          onCancel={close}
          onConfirm={() => {
            void setPublishing('auto').then(close);
          }}
        />
      )}
    </>
  );
}

/** The top bar of the chosen drawing: mark, project filter, publishing, Show activity, Pause all work, Settings. */
export function TopBar(): React.JSX.Element {
  const { t } = useWords();
  const navigate = useNavigate();
  const { projects, projectFilter, setProjectFilter, activityShown, setActivityShown } = useShell();
  const { status, pause, resume } = useStatus();
  const items = [
    { id: ALL, label: t('app.nav.all_projects') },
    ...(projects.state === 'ready' ? projects.data.map((p) => ({ id: p.id, label: p.name })) : []),
  ];
  const paused = status?.paused ?? false;
  const navEntries = useContributions('nav');
  return (
    <header className="topbar">
      <button
        type="button"
        className="topbar__home"
        aria-label={t('app.name')}
        onClick={() => {
          navigate('/');
        }}
      >
        <PeonyMark size={44} variant="a1" />
        <span className="topbar__name">{t('app.name')}</span>
      </button>
      <nav aria-label={t('app.nav.projects')} className="topbar__tabs">
        <Tabs
          label={t('app.nav.projects')}
          items={items}
          value={projectFilter ?? ALL}
          onChange={(id) => {
            setProjectFilter(id === ALL ? null : id);
          }}
        />
      </nav>
      <span className="topbar__spacer" />
      <PublishingControl />
      {!activityShown && (
        <Button
          variant="second"
          onClick={() => {
            setActivityShown(true);
          }}
        >
          {t('app.show_activity')}
        </Button>
      )}
      <Button
        variant="second"
        onClick={() => {
          void (paused ? resume() : pause());
        }}
      >
        {paused ? t('app.resume') : t('app.pause')}
      </Button>
      {navEntries.map((c) => (
        <Button
          key={c.moduleId}
          variant="text"
          onClick={() => {
            navigate(`/modules/${c.moduleId}`);
          }}
        >
          {c.label}
        </Button>
      ))}
      <Button
        variant="text"
        onClick={() => {
          navigate('/settings');
        }}
      >
        {t('app.settings')}
      </Button>
    </header>
  );
}
