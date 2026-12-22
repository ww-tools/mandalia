// The Setup view: the first run of mandalia. It talks to the setup server on this computer (client.ts), shows the
// eleven pages of spec 10 under five stations, and keeps nothing that the server does not.
import { Fragment, useCallback, useEffect, useRef } from 'react';
import { useNavigate, useParams } from '../../app/router.tsx';
import { PeonyMark } from '../../mark/PeonyMark.tsx';
import { usePreferences } from '../../theme/preferences.tsx';
import { Button, Loading } from '../../ui/index.ts';
import { tk, useWords } from '../../words/index.ts';
import { useWizardEnv } from './context.tsx';
import { useSetup } from './controller.ts';
import type { Controller, Lost } from './controller.ts';
import { firstOpenPage, isPageId, PAGES, STATIONS, stationIndex } from './model.ts';
import type { PageId } from './model.ts';
import { ProblemBox } from './Parts.tsx';
import { ConnectPage } from './pages/Connect.tsx';
import { DependenciesPage } from './pages/Dependencies.tsx';
import { FinishPage } from './pages/Finish.tsx';
import { FoldersPage } from './pages/Folders.tsx';
import { InstancePage } from './pages/Instance.tsx';
import { LookPage } from './pages/Look.tsx';
import { OptionsPage, ProjectPage } from './pages/Options.tsx';
import { PreflightPage } from './pages/Preflight.tsx';
import { Welcome } from './pages/Welcome.tsx';
import './setup.css';
import type { WizardView } from './types.ts';

function Stations({ current }: { current: number }): React.JSX.Element {
  const { t } = useWords();
  return (
    <ol className="setup-stations" aria-label={t('setup.stations_label')}>
      {STATIONS.map((station, index) => (
        <li key={station} className="setup-station" aria-current={index === current ? 'step' : undefined}>
          <span className="setup-station__name">
            {index + 1}. {tk(`setup.station.${station}`)}
          </span>
          <span className="setup-station__caption">{tk(`setup.station.${station}.caption`)}</span>
        </li>
      ))}
    </ol>
  );
}

function Header({ ctl }: { ctl: Controller | null }): React.JSX.Element {
  const { t, tn } = useWords();
  const changes = ctl === null ? 0 : ctl.view.changes.length;
  return (
    <div className="setup-header">
      <PeonyMark size={44} />
      <span className="setup-header__name">{t('app.name')}</span>
      <span className="setup-header__sub">{t('setup.title')}</span>
      <span className="setup-header__space" />
      <span className="setup-header__state">{changes === 0 ? t('setup.untouched') : tn('setup.changed', changes)}</span>
      {ctl !== null && (
        <Button variant="text" onClick={ctl.closeLater}>
          {t('setup.close_later')}
        </Button>
      )}
    </div>
  );
}

/** A screen that replaces the page moves focus to its heading, so a keyboard or a screen reader is not left behind. */
function useHeadingFocus(): React.RefObject<HTMLHeadingElement | null> {
  const ref = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    ref.current?.focus();
  }, []);
  return ref;
}

function Lose({ lost, onRetry }: { lost: Lost; onRetry: () => void }): React.JSX.Element {
  const heading = useHeadingFocus();
  const { t } = useWords();
  const key = lost.restarting ? 'restarting' : lost.failure === 'signed_out' ? 'signed_out' : 'unreachable';
  return (
    <section className="setup-main" aria-labelledby="setup-lost-title">
      <div className="ui-error setup-problem" role="alert">
        <h1 id="setup-lost-title" className="ui-error__happened" ref={heading} tabIndex={-1}>
          {tk(`setup.lost.${key}.happened`)}
        </h1>
        <p className="ui-error__means">{tk(`setup.lost.${key}.means`)}</p>
        <Button variant="main" onClick={onRetry}>
          {t('ui.try_again')}
        </Button>
      </div>
    </section>
  );
}

function Ended({ kind, unsaved, onResume }: { kind: 'finished' | 'paused'; unsaved: boolean; onResume: () => void }): React.JSX.Element {
  const heading = useHeadingFocus();
  const { t } = useWords();
  const navigate = useNavigate();
  return (
    <section className="setup-main" aria-labelledby="setup-end-title">
      <h1 id="setup-end-title" ref={heading} tabIndex={-1}>{kind === 'finished' ? t('setup.end.finished.title') : t('setup.end.paused.title')}</h1>
      <p>{kind === 'finished' ? t('setup.end.finished.body') : t('setup.end.paused.body')}</p>
      {unsaved && <p className="ui-field__error">{t('setup.end.unsaved')}</p>}
      {kind === 'finished' ? (
        <Button
          onClick={() => {
            navigate('/');
          }}
        >
          {t('setup.end.open')}
        </Button>
      ) : (
        <Button onClick={onResume}>{t('setup.end.resume')}</Button>
      )}
    </section>
  );
}

function pageFor(id: PageId, ctl: Controller): React.JSX.Element {
  switch (id) {
    case 'welcome':
      return <Welcome ctl={ctl} />;
    case 'look':
      return <LookPage ctl={ctl} />;
    case 'folders':
      return <FoldersPage ctl={ctl} />;
    case 'preflight':
      return <PreflightPage ctl={ctl} />;
    case 'dependencies':
      return <DependenciesPage ctl={ctl} />;
    case 'instance':
      return <InstancePage ctl={ctl} />;
    case 'runtime':
      return <ConnectPage ctl={ctl} kind="runtime" />;
    case 'forge':
      return <ConnectPage ctl={ctl} kind="forge" />;
    case 'options':
      return <OptionsPage ctl={ctl} />;
    case 'project':
      return <ProjectPage ctl={ctl} />;
    case 'finish':
      return <FinishPage ctl={ctl} />;
  }
}

export function SetupView(): React.JSX.Element {
  const env = useWizardEnv();
  const { station } = useParams();
  const navigate = useNavigate();
  const { personal, update } = usePreferences();
  const stationRef = useRef(station);
  stationRef.current = station;
  const nameRef = useRef(personal.you.name);
  nameRef.current = personal.you.name;
  const pageId: PageId = isPageId(station) ? station : 'welcome';

  const onFirst = useCallback(
    (view: WizardView): void => {
      if (!isPageId(stationRef.current)) navigate(`/setup/${firstOpenPage(view)}`, { replace: true });
      // The suggested name is the first name of this computer's account, where the system gives one.
      if (nameRef.current === '' && view.account_name !== undefined && view.account_name !== '') {
        void update({ you: { name: view.account_name } }, { persist: false });
      }
    },
    [navigate, update],
  );

  const { state, controller, retryConnection } = useSetup(env.client, env.pollMs, pageId, onFirst);
  const { t } = useWords();
  const current = controller === null ? 0 : stationIndex(PAGES.find((p) => p.id === pageId)?.station ?? 'place');

  let body: React.JSX.Element;
  if (state.ending !== null) {
    body = <Ended kind={state.ending} unsaved={state.unsaved} onResume={controller === null ? retryConnection : controller.resume} />;
  } else if (state.lost !== null) {
    body = <Lose lost={state.lost} onRetry={retryConnection} />;
  } else if (controller === null) {
    body = (
      <section className="setup-main">
        {state.problem === null ? <Loading /> : <ProblemBox problem={state.problem} />}
      </section>
    );
  } else {
    body = <Fragment key={pageId}>{pageFor(pageId, controller)}</Fragment>;
  }

  return (
    <div className="setup">
      <Header ctl={state.ending === null && state.lost === null ? controller : null} />
      <Stations current={current} />
      {state.view?.sandbox === true && <p className="setup-sandbox">{t('setup.sandbox')}</p>}
      <div className="setup-layout">{body}</div>
    </div>
  );
}
